use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::{Arc, Mutex};

use axum::Extension;
use axum::Json;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use chrono::{DateTime, Utc};
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::session_enrichment::{
    SessionEnrichmentCache, SessionPullRequestInfo, SessionTaskMetadata,
    normalized_pull_request_key,
};
use crate::commands::agent::bg_tasks;
use crate::commands::agent::proposal::ProposalBody;
use crate::commands::agent::session_status;
use crate::commands::agent::store;
#[cfg(test)]
use crate::commands::agent::tq_session_tasks::SessionTask as LinkedSessionTask;
use crate::commands::agent::types::{
    DisplayStatus, Engine, Session, SessionStatus, WebUiRegistration,
};
use crate::commands::agent::user_turn::{UserTurnKind, user_turns};
use crate::commands::agent::vibe::VibeState;
use crate::commands::agent::work_types::{
    SessionWorkType, SessionWorkTypeView, WorkTypeDisplayView, work_type_views_by_session_id,
};
use crate::infra::github::{PrCiState, PrState};
use crate::infra::tq::{TqClient, TqTaskDetails, TqTaskSearchResult, TqTaskSummary};
use crate::shared::config::Config;
use crate::shared::config::{self, AgentConfig};

mod category;
mod question_preview;
mod ready_to_merge;
use self::category::{
    SessionCategory, SessionKind, TodoLaterCategoryContext, categories_for_with_todo_later,
    categories_with_blockers, kind_for_with_todo,
};
use self::ready_to_merge::ready_to_merge_sessions;
mod blocker_summary;
use self::blocker_summary::{
    SessionBlockerSummary, summarize_target_blockers, summarize_task_blockers,
    until_done_targets_for_session,
};
mod sorting;
use self::sorting::sort_session_views;
mod running_tasks;
use self::running_tasks::RunningTaskCounts;
mod recent_ended;
use self::recent_ended::recent_ended_session_ids;
use super::blockers::SessionBlockerView;
mod project;
use self::project::{
    RepoNameCache, repo_name_cache, resolve_parent_project, resolve_project, resolve_repo,
    resolve_repos_for_sessions,
};
mod title_cache;
use self::title_cache::{display_name as session_display_name, title_cache};
mod vibe;
use self::vibe::{VibeAncestorLoader, states_for_sessions};
mod feed;
mod task_selection;
mod tree;
mod until_done;
mod wait_candidates;
use self::feed::{
    SessionSnapshotCache, SessionsFeedResponse, SessionsQuery, session_feed_response,
};
use self::question_preview::question_previews;
pub(super) use self::task_selection::primary_task_id;
use self::until_done::{SessionUntilDoneView, UntilDoneState};
mod agent_wait;
use self::agent_wait::AgentWaitView;
mod todo_summary;
use self::todo_summary::{FoldedTodoSummary, summarize as summarize_todos};
mod views;
use self::views::{SessionViewDetails, session_views};
mod waiting_items;
use self::waiting_items::{
    WaitingContext, WaitingItem, first_line, folded_todo_waiting_items, load_permission_requests,
    stored_waiting_items, unlisted_waiting_items, waiting_items,
};
mod referenced;
pub(super) use self::referenced::ReferencedSessions;
mod pending_status;
use self::pending_status::include_pending_status_for_snapshot;

pub(super) fn cached_session_display_name(session: &Session) -> String {
    session_display_name(title_cache(), session)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct TqTaskView {
    id: String,
    number: u32,
    title: String,
    priority: Option<i32>,
    is_closed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    updated_at: Option<chrono::DateTime<chrono::Utc>>,
    /// The rank of `priority` in the order configured in tq.
    #[serde(skip_serializing_if = "Option::is_none")]
    priority_order: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct ParentSessionView {
    id: String,
    title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct PullRequestView {
    number: u64,
    state: PrState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionPullRequestView {
    number: u64,
    owner: String,
    repo: String,
    title: String,
    url: String,
    head_sha: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mergeable: Option<crate::infra::github::PrMergeableState>,
    state: PrState,
    ci_state: PrCiState,
    is_current_branch: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    closed_at: Option<DateTime<Utc>>,
    /// Set in the session list only, under one session per pull request.
    #[serde(skip_serializing_if = "Option::is_none")]
    ready_to_merge_since: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SessionRowView {
    id: String,
    engine: Engine,
    work_type: Option<String>,
    work_type_nav_label: Option<String>,
    work_type_display: Option<WorkTypeDisplayView>,
    category: SessionCategory,
    kind: Option<SessionKind>,
    title: String,
    preview: Option<String>,
    read_at: Option<DateTime<Utc>>,
    elapsed_seconds: u64,
    task: Option<TqTaskView>,
    repo: String,
    vibe_mode: VibeState,
}

struct SessionRowDetails {
    category: SessionCategory,
    kind: Option<SessionKind>,
    work_type_view: SessionWorkTypeView,
    title: String,
    preview: Option<String>,
    elapsed_seconds: u64,
    task: Option<TqTaskView>,
    repo: String,
    vibe_mode: VibeState,
}

impl SessionRowView {
    fn new(session: &Session, details: SessionRowDetails) -> Self {
        Self {
            id: session.session_id.clone(),
            engine: session.engine,
            work_type: session.work_type.clone(),
            work_type_nav_label: details.work_type_view.nav_label,
            work_type_display: details.work_type_view.display,
            category: details.category,
            kind: details.kind,
            title: details.title,
            preview: details.preview,
            read_at: session.read_at,
            elapsed_seconds: details.elapsed_seconds,
            task: details.task,
            repo: details.repo,
            vibe_mode: details.vibe_mode,
        }
    }
}

fn session_pull_request_view(pull_request: &SessionPullRequestInfo) -> SessionPullRequestView {
    SessionPullRequestView {
        number: pull_request.progress.pull_request.number,
        owner: pull_request.owner.clone(),
        repo: pull_request.repo.clone(),
        title: pull_request.progress.pull_request.title.clone(),
        url: pull_request.progress.pull_request.url.clone(),
        head_sha: pull_request.progress.head_sha.clone(),
        mergeable: pull_request.progress.mergeable,
        state: pull_request.progress.pull_request.state.clone(),
        ci_state: pull_request.progress.ci_state,
        is_current_branch: pull_request.from_cwd_branch,
        closed_at: pull_request.progress.closed_at,
        ready_to_merge_since: None,
    }
}

fn current_branch_pull_request(
    pull_requests: &[SessionPullRequestInfo],
) -> Option<&SessionPullRequestInfo> {
    pull_requests
        .iter()
        .find(|pull_request| pull_request.from_cwd_branch)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum SessionActivityStatus {
    Working,
    Waiting,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SessionView {
    #[serde(flatten)]
    row: SessionRowView,
    is_paused: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_ended: Option<bool>,
    #[serde(skip_serializing_if = "is_false")]
    is_archived: bool,
    #[serde(skip_serializing_if = "is_false")]
    is_closed: bool,
    #[serde(skip_serializing_if = "is_false")]
    is_sweep_signaled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_reply_line: Option<String>,
    activity_status: SessionActivityStatus,
    waiting_reason: Option<String>,
    waiting_for_background_tasks: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    running_task_counts: Option<RunningTaskCounts>,
    category_when_not_later: SessionCategory,
    updated_at: DateTime<Utc>,
    unread: bool,
    tasks: Vec<TqTaskView>,
    branch: Option<String>,
    worktree_path: Option<String>,
    can_open_in_terminal: bool,
    project: String,
    parent: Option<ParentSessionView>,
    has_session_tree: bool,
    ancestor_session_ids: Vec<String>,
    launch_id: Option<String>,
    pull_request: Option<SessionPullRequestView>,
    pull_requests: Vec<SessionPullRequestView>,
    crit_url: Option<String>,
    is_waiting_for_crit_review: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    web_uis: Vec<WebUiRegistration>,
    later_until: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_wait: Option<AgentWaitView>,
    #[serde(skip_serializing_if = "is_false")]
    until_done_needs_action: bool,
    #[serde(flatten)]
    until_done: SessionUntilDoneView,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    blockers: Vec<SessionBlockerView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    waiting_for_blocker_count: Option<usize>,
    is_today: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    compacting_started_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    compaction_estimate_seconds: Option<u64>,
    #[serde(skip_serializing_if = "is_false")]
    restart_when_idle: bool,
    #[serde(skip_serializing_if = "is_zero")]
    todo_later_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    todo_later_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pending_card_revision: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    review_document_ids: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    waiting_items: Vec<WaitingItem>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    unlisted_waiting_items: Vec<WaitingItem>,
    // Side-table writes can change `/messages` without changing serialized session fields.
    #[serde(skip)]
    rev: i64,
}

impl SessionView {
    pub(super) fn id(&self) -> &str {
        &self.row.id
    }
}

impl std::ops::Deref for SessionView {
    type Target = SessionRowView;

    fn deref(&self) -> &Self::Target {
        &self.row
    }
}

impl std::ops::DerefMut for SessionView {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.row
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionsResponse {
    revision: i64,
    sessions: Vec<SessionView>,
}

pub(super) struct SessionSnapshot {
    revision: i64,
    sessions: Vec<Arc<Session>>,
    all_sessions: Vec<Arc<Session>>,
    closed_session_ids: HashSet<String>,
    web_states: Vec<store::WatchWebSessionState>,
    repo_by_id: HashMap<String, String>,
    work_type_views_by_id: HashMap<String, SessionWorkTypeView>,
    session_revisions: HashMap<String, i64>,
    unanswered_proposal_titles: HashMap<String, String>,
    unanswered_todo_titles: HashMap<String, String>,
    folded_todo_summaries: HashMap<String, FoldedTodoSummary>,
    /// Waiting items that come from the session store.
    stored_waiting_items: HashMap<String, Vec<WaitingItem>>,
    folded_todo_waiting_items: HashMap<String, Vec<WaitingItem>>,
    registry_task_counts: HashMap<String, usize>,
    pending_card_revisions: HashMap<String, String>,
    agent_config: AgentConfig,
    vibe_config: Arc<Config>,
    vibe_ancestor_loader: VibeAncestorLoader,
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

fn is_false(value: &bool) -> bool {
    !value
}

pub(super) async fn session_vibe_modes(
    snapshot: &SessionSnapshot,
    sessions: &[Session],
    repo_by_id: &HashMap<String, String>,
) -> Result<Vec<VibeState>, StatusCode> {
    let sessions = sessions.to_vec();
    let all_sessions = snapshot.all_sessions.clone();
    let repo_by_id = repo_by_id.clone();
    let config = snapshot.vibe_config.clone();
    let ancestor_loader = snapshot.vibe_ancestor_loader.clone();
    tokio::task::spawn_blocking(move || {
        states_for_sessions(
            &sessions,
            &all_sessions,
            &repo_by_id,
            &config,
            |session_id| ancestor_loader(session_id),
        )
    })
    .await
    .map_err(|error| {
        tracing::error!(%error, "failed to resolve session vibe states");
        StatusCode::INTERNAL_SERVER_ERROR
    })?
    .map_err(|error| {
        tracing::warn!(%error, "failed to load session vibe state");
        StatusCode::INTERNAL_SERVER_ERROR
    })
}

trait SessionSource: Clone + Send + Sync + 'static {
    fn load_snapshot(&self) -> impl Future<Output = anyhow::Result<SessionSnapshot>> + Send;

    fn resolve_session_titles<'a>(
        &'a self,
        sessions: &'a [Session],
    ) -> impl Future<Output = anyhow::Result<HashMap<String, String>>> + Send + 'a;

    fn agent_response_timestamps<'a>(
        &'a self,
        session_ids: &'a [String],
    ) -> impl Future<Output = anyhow::Result<HashMap<String, DateTime<Utc>>>> + Send + 'a;

    fn question_previews(
        &self,
        _sessions: &[Session],
    ) -> impl Future<Output = anyhow::Result<HashMap<String, String>>> + Send {
        async { Ok(HashMap::new()) }
    }

    /// Inputs of the pending permission requests, by request ID.
    fn permission_requests(
        &self,
        _sessions: &[Session],
    ) -> impl Future<Output = HashMap<String, store::PermissionRequestData>> + Send {
        async { HashMap::new() }
    }

    fn fetch_task_metadata(
        &self,
        sessions: &[Session],
    ) -> impl Future<Output = SessionTaskMetadata> + Send;

    fn fetch_task_metadata_with_fresh_blocker_ids<'a>(
        &'a self,
        sessions: &'a [Session],
    ) -> impl Future<Output = (SessionTaskMetadata, HashSet<String>)> + Send + 'a {
        async move { (self.fetch_task_metadata(sessions).await, HashSet::new()) }
    }

    fn until_done_state<'a>(
        &'a self,
        _session_ids: &'a [String],
    ) -> impl Future<Output = anyhow::Result<UntilDoneState>> + Send + 'a {
        async { Ok(UntilDoneState::default()) }
    }

    fn fetch_pull_requests(
        &self,
        sessions: &[Session],
        task_metadata: &SessionTaskMetadata,
    ) -> impl Future<Output = HashMap<String, Vec<SessionPullRequestInfo>>> + Send;

    fn retain_session_pr_snapshots(
        &self,
        _sessions: &[Session],
    ) -> impl Future<Output = ()> + Send {
        async {}
    }

    /// Repositories of referenced sessions; the snapshot resolves them for living sessions only.
    fn resolve_referenced_repos<'a>(
        &'a self,
        snapshot: &'a SessionSnapshot,
        _sessions: &'a [Session],
    ) -> impl Future<Output = Result<HashMap<String, String>, StatusCode>> + Send + 'a {
        async move { Ok(snapshot.repo_by_id.clone()) }
    }

    /// tq and GitHub data for referenced sessions, fetched before returning. Cached values
    /// stand in when a fetch fails or times out.
    fn fetch_referenced_enrichment<'a>(
        &'a self,
        sessions: &'a [Session],
    ) -> impl Future<
        Output = (
            SessionTaskMetadata,
            HashMap<String, Vec<SessionPullRequestInfo>>,
        ),
    > + Send
    + 'a {
        async move {
            let task_metadata = self.fetch_task_metadata(sessions).await;
            let pull_requests = self.fetch_pull_requests(sessions, &task_metadata).await;
            (task_metadata, pull_requests)
        }
    }

    /// Like [`Self::fetch_referenced_enrichment`], but only what is already cached.
    fn cached_referenced_enrichment<'a>(
        &'a self,
        _sessions: &'a [Session],
    ) -> impl Future<
        Output = (
            SessionTaskMetadata,
            HashMap<String, Vec<SessionPullRequestInfo>>,
        ),
    > + Send
    + 'a {
        async { (SessionTaskMetadata::default(), HashMap::new()) }
    }

    fn fetch_wait_task_details<'a>(
        &'a self,
        task_id: &'a str,
    ) -> impl Future<Output = anyhow::Result<TqTaskDetails>> + Send + 'a {
        async move {
            let client = tokio::task::spawn_blocking(TqClient::detect)
                .await?
                .ok_or_else(|| anyhow::anyhow!("tq CLI is unavailable"))?;
            Ok(client.task_details(task_id).await?)
        }
    }

    fn search_wait_tasks<'a>(
        &'a self,
        query: &'a str,
    ) -> impl Future<Output = anyhow::Result<Vec<TqTaskSearchResult>>> + Send + 'a {
        async move {
            let client = tokio::task::spawn_blocking(TqClient::detect)
                .await?
                .ok_or_else(|| anyhow::anyhow!("tq CLI is unavailable"))?;
            Ok(client.search_tasks(query).await?)
        }
    }

    fn fetch_wait_task_summaries(
        &self,
        task_ids: &HashSet<String>,
    ) -> impl Future<Output = anyhow::Result<Vec<TqTaskSummary>>> + Send + '_ {
        let task_ids = task_ids.clone();
        async move {
            if task_ids.is_empty() {
                return Ok(Vec::new());
            }
            let client = tokio::task::spawn_blocking(TqClient::detect)
                .await?
                .ok_or_else(|| anyhow::anyhow!("tq CLI is unavailable"))?;
            Ok(client.list_tasks(&task_ids).await?)
        }
    }

    fn now(&self) -> DateTime<Utc>;
}

#[derive(Clone)]
struct LiveSessionSource {
    store: store::WatchWebReadStore,
    enrichment: SessionEnrichmentCache,
    message_loaders: super::messages::RouteLoaders,
}

impl SessionSource for LiveSessionSource {
    async fn load_snapshot(&self) -> anyhow::Result<SessionSnapshot> {
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || load_snapshot(&store)).await?
    }

    async fn resolve_session_titles(
        &self,
        sessions: &[Session],
    ) -> anyhow::Result<HashMap<String, String>> {
        let sessions = sessions.to_vec();
        tokio::task::spawn_blocking(move || {
            sessions
                .iter()
                .map(|session| {
                    (
                        session.session_id.clone(),
                        session_display_name(title_cache(), session),
                    )
                })
                .collect()
        })
        .await
        .map_err(Into::into)
    }

    async fn agent_response_timestamps(
        &self,
        session_ids: &[String],
    ) -> anyhow::Result<HashMap<String, DateTime<Utc>>> {
        let read_store = self.store.clone();
        let session_ids = session_ids.to_vec();
        tokio::task::spawn_blocking(move || {
            read_store.agent_response_timestamps_for_sessions(&session_ids)
        })
        .await?
    }

    async fn question_previews(
        &self,
        sessions: &[Session],
    ) -> anyhow::Result<HashMap<String, String>> {
        let sessions = sessions.to_vec();
        let loaders = self.message_loaders.clone();
        tokio::task::spawn_blocking(move || question_previews(&sessions, &loaders)).await?
    }

    async fn permission_requests(
        &self,
        sessions: &[Session],
    ) -> HashMap<String, store::PermissionRequestData> {
        let sessions = sessions.to_vec();
        let loaders = self.message_loaders.clone();
        tokio::task::spawn_blocking(move || load_permission_requests(&sessions, &loaders))
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "failed to load session permission requests");
                HashMap::new()
            })
    }

    async fn fetch_task_metadata(&self, sessions: &[Session]) -> SessionTaskMetadata {
        self.enrichment.task_metadata(sessions).await
    }

    async fn fetch_task_metadata_with_fresh_blocker_ids(
        &self,
        sessions: &[Session],
    ) -> (SessionTaskMetadata, HashSet<String>) {
        self.enrichment
            .task_metadata_with_fresh_blocker_task_ids(sessions)
            .await
    }

    async fn until_done_state(&self, session_ids: &[String]) -> anyhow::Result<UntilDoneState> {
        until_done::load_state(self.store.clone(), session_ids).await
    }

    async fn fetch_pull_requests(
        &self,
        sessions: &[Session],
        task_metadata: &SessionTaskMetadata,
    ) -> HashMap<String, Vec<SessionPullRequestInfo>> {
        self.enrichment.pull_requests(sessions, task_metadata).await
    }

    fn retain_session_pr_snapshots(&self, sessions: &[Session]) -> impl Future<Output = ()> + Send {
        self.enrichment.retain_session_pr_snapshots(sessions)
    }

    async fn resolve_referenced_repos(
        &self,
        snapshot: &SessionSnapshot,
        sessions: &[Session],
    ) -> Result<HashMap<String, String>, StatusCode> {
        let sessions = sessions.to_vec();
        let all_sessions = snapshot.all_sessions.clone();
        tokio::task::spawn_blocking(move || {
            // Old directories in the shared cache would push the list's repositories out of it.
            let repo_cache = RepoNameCache::default();
            resolve_repos_for_sessions(&sessions, &all_sessions, &repo_cache, resolve_repo)
        })
        .await
        .map_err(|error| {
            tracing::error!(%error, "failed to resolve referenced session repositories");
            StatusCode::INTERNAL_SERVER_ERROR
        })
    }

    async fn fetch_referenced_enrichment(
        &self,
        sessions: &[Session],
    ) -> (
        SessionTaskMetadata,
        HashMap<String, Vec<SessionPullRequestInfo>>,
    ) {
        let task_metadata = self.enrichment.task_metadata_now(sessions).await;
        let pull_requests = self
            .enrichment
            .pull_requests_now(sessions, &task_metadata)
            .await;
        (task_metadata, pull_requests)
    }

    async fn cached_referenced_enrichment(
        &self,
        sessions: &[Session],
    ) -> (
        SessionTaskMetadata,
        HashMap<String, Vec<SessionPullRequestInfo>>,
    ) {
        let task_metadata = self.enrichment.cached_task_metadata().await;
        let pull_requests = self
            .enrichment
            .cached_pull_requests(sessions, &task_metadata)
            .await;
        (task_metadata, pull_requests)
    }

    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

pub(super) fn router(
    store: store::WatchWebReadStore,
    enrichment: SessionEnrichmentCache,
    message_loaders: super::messages::RouteLoaders,
) -> Router {
    router_with_source(LiveSessionSource {
        store,
        enrichment,
        message_loaders,
    })
}

fn router_with_source<S: SessionSource>(source: S) -> Router {
    router_with_source_and_cache(
        source,
        Arc::new(Mutex::new(SessionSnapshotCache::default())),
    )
}

fn router_with_source_and_cache<S: SessionSource>(
    source: S,
    snapshot_cache: Arc<Mutex<SessionSnapshotCache>>,
) -> Router {
    Router::new()
        .route("/sessions", get(list_sessions::<S>))
        .route("/sessions/{session_id}/tree", get(tree::session_tree::<S>))
        .route(
            "/sessions/{session_id}/wait-candidates",
            get(wait_candidates::wait_candidates::<S>),
        )
        .layer(Extension(snapshot_cache))
        .with_state(source)
}

async fn list_sessions<S: SessionSource>(
    State(source): State<S>,
    Query(query): Query<SessionsQuery>,
    Extension(snapshot_cache): Extension<Arc<Mutex<SessionSnapshotCache>>>,
) -> Result<Json<SessionsFeedResponse>, StatusCode> {
    let snapshot = match source.load_snapshot().await {
        Ok(snapshot) => snapshot,
        Err(error) => {
            tracing::warn!(%error, "failed to load agent session list");
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
    };

    let mut response_session_refs = snapshot.sessions.clone();
    let mut response_session_ids = response_session_refs
        .iter()
        .map(|session| session.session_id.clone())
        .collect::<HashSet<_>>();
    let recent_ended_session_ids =
        recent_ended_session_ids(&snapshot.all_sessions, &snapshot.closed_session_ids);
    response_session_refs.extend(
        snapshot
            .all_sessions
            .iter()
            .filter(|session| {
                session.status == SessionStatus::Ended
                    && !snapshot.closed_session_ids.contains(&session.session_id)
                    && (recent_ended_session_ids.contains(&session.session_id)
                        || snapshot
                            .unanswered_proposal_titles
                            .contains_key(&session.session_id)
                        || snapshot
                            .unanswered_todo_titles
                            .contains_key(&session.session_id)
                        || snapshot
                            .folded_todo_summaries
                            .contains_key(&session.session_id))
            })
            .filter(|session| response_session_ids.insert(session.session_id.clone()))
            .cloned(),
    );
    let response_sessions = response_session_refs
        .iter()
        .map(|session| session.as_ref().clone())
        .collect::<Vec<_>>();
    let until_done_state = until_done::load_state_or_default(&source, &response_sessions).await;
    let (task_metadata, _fresh_blocker_task_ids) = source
        .fetch_task_metadata_with_fresh_blocker_ids(&response_sessions)
        .await;
    source.retain_session_pr_snapshots(&response_sessions).await;
    let (pull_requests, question_previews, permission_requests) = tokio::join!(
        source.fetch_pull_requests(&response_sessions, &task_metadata),
        source.question_previews(&response_sessions),
        source.permission_requests(&response_sessions),
    );
    let question_previews = question_previews.unwrap_or_else(|error| {
        tracing::warn!(%error, "failed to load session question previews");
        HashMap::new()
    });
    let mut sessions = session_views(
        &source,
        &snapshot,
        &response_sessions,
        &snapshot.repo_by_id,
        SessionViewDetails {
            until_done_state,
            task_metadata,
            pull_requests,
            question_previews,
            permission_requests: Some(permission_requests),
        },
    )
    .await?;

    sort_session_views(&mut sessions);

    let response = SessionsResponse {
        revision: snapshot.revision,
        sessions,
    };

    Ok(Json(session_feed_response(
        &snapshot_cache,
        query.since.as_deref(),
        response,
    )?))
}

fn load_snapshot(read_store: &store::WatchWebReadStore) -> anyhow::Result<SessionSnapshot> {
    let (mut all_sessions, session_revisions) = read_store.list_all_sessions_with_revisions()?;
    let registry_task_counts = match bg_tasks::tasks_dir() {
        Ok(tasks_root) => include_pending_status_for_snapshot(&mut all_sessions, &tasks_root),
        Err(error) => all_sessions
            .iter_mut()
            .map(|session| {
                let session_id = session.session_id.clone();
                session_status::warn_pending_status_registry_error(&session_id, &error);
                if !session
                    .pending_bg_task_ids
                    .contains(crate::commands::agent::types::BG_RUN_PENDING_TASK_MARKER)
                {
                    session_status::mark_pending_status(Arc::make_mut(session));
                }
                (session_id, 1)
            })
            .collect(),
    };
    let sessions = all_sessions
        .iter()
        .filter(|session| session.is_living())
        .cloned()
        .collect::<Vec<_>>();
    let revision = read_store.session_store_revision()?;
    let repo_by_id =
        resolve_repos_for_sessions(&sessions, &all_sessions, repo_name_cache(), resolve_repo);
    let visible_session_ids = all_sessions
        .iter()
        .map(|session| session.session_id.as_str())
        .collect::<HashSet<_>>();
    let (unanswered_proposals, incomplete_todos, unanswered_proposal_titles) =
        visible_pending_cards(
            read_store.all_unanswered_agent_proposals()?,
            read_store.all_incomplete_agent_todos()?,
            &visible_session_ids,
        )?;
    let stored_waiting_items = stored_waiting_items(&unanswered_proposals, &incomplete_todos)?;
    let (unanswered_todo_titles, folded_todo_summaries) = summarize_todos(
        incomplete_todos
            .iter()
            .map(|todo| (todo.session_id.clone(), todo.title.clone(), todo.folded)),
    );
    let pending_card_revisions =
        build_pending_card_revisions(&unanswered_proposals, &incomplete_todos);
    let closed_session_ids = read_store.closed_session_ids()?;

    let mut config = config::load_config_or_default();
    let work_type_views_by_id = work_type_views_by_session_id(
        &config.agent,
        &config.repos,
        sessions.iter().map(|session| SessionWorkType {
            session_id: &session.session_id,
            cwd: &session.cwd,
            work_type: session.work_type.as_deref(),
        }),
        &repo_by_id,
    );
    let agent_config = std::mem::take(&mut config.agent);

    Ok(SessionSnapshot {
        revision,
        sessions,
        all_sessions,
        closed_session_ids,
        web_states: read_store.watch_web_session_states()?,
        repo_by_id,
        work_type_views_by_id,
        session_revisions,
        unanswered_proposal_titles,
        unanswered_todo_titles,
        folded_todo_summaries,
        stored_waiting_items,
        folded_todo_waiting_items: folded_todo_waiting_items(&incomplete_todos),
        registry_task_counts,
        pending_card_revisions,
        agent_config,
        vibe_config: Arc::new(config),
        vibe_ancestor_loader: {
            let read_store = read_store.clone();
            Arc::new(move |session_id| read_store.load_session(session_id))
        },
    })
}

fn visible_pending_cards(
    proposals: Vec<store::UnansweredProposalRow>,
    todos: Vec<store::IncompleteAgentTodo>,
    visible_session_ids: &HashSet<&str>,
) -> anyhow::Result<(
    Vec<store::UnansweredProposalRow>,
    Vec<store::IncompleteAgentTodo>,
    HashMap<String, String>,
)> {
    let proposals = proposals
        .into_iter()
        .filter(|(session_id, _, _, _)| visible_session_ids.contains(session_id.as_str()))
        .collect::<Vec<_>>();
    let mut proposal_titles = HashMap::new();
    for (session_id, _seq, body, _created_at) in &proposals {
        let proposal: ProposalBody = serde_json::from_str(body)?;
        proposal_titles
            .entry(session_id.clone())
            .or_insert(proposal.title);
    }
    let todos = todos
        .into_iter()
        .filter(|todo| visible_session_ids.contains(todo.session_id.as_str()))
        .collect();
    Ok((proposals, todos, proposal_titles))
}

fn build_pending_card_revisions(
    proposals: &[store::UnansweredProposalRow],
    todos: &[store::IncompleteAgentTodo],
) -> HashMap<String, String> {
    let mut revisions = HashMap::<String, Sha256>::new();
    for (session_id, seq, body, _created_at) in proposals {
        let revision = revisions.entry(session_id.clone()).or_default();
        revision.update(b"proposal\0");
        revision.update((*seq).to_be_bytes());
        revision.update((body.len() as u64).to_be_bytes());
        revision.update(body.as_bytes());
    }
    for todo in todos {
        let revision = revisions.entry(todo.session_id.clone()).or_default();
        revision.update(b"todo\0");
        revision.update(todo.seq.to_be_bytes());
        revision.update((todo.title.len() as u64).to_be_bytes());
        revision.update(todo.title.as_bytes());
        match &todo.detail {
            Some(detail) => {
                revision.update([1]);
                revision.update((detail.len() as u64).to_be_bytes());
                revision.update(detail.as_bytes());
            }
            None => revision.update([0]),
        }
        revision.update([u8::from(todo.folded)]);
        revision.update([u8::from(todo.added_folded)]);
    }
    revisions
        .into_iter()
        .map(|(session_id, revision)| {
            let digest = revision.finalize();
            (session_id, crate::shared::hex::encode(&digest))
        })
        .collect()
}

fn session_tree_related_ids(sessions: &[Arc<Session>]) -> HashSet<String> {
    let tree_sessions = sessions
        .iter()
        .filter(|session| session.status != SessionStatus::Ended)
        .cloned()
        .collect::<Vec<_>>();
    let tree_session_ids = tree_sessions
        .iter()
        .map(|session| session.session_id.as_str())
        .collect::<HashSet<_>>();
    let parent_ids = tree::session_parent_ids(&tree_sessions, &tree_session_ids);

    let mut related_ids = HashSet::new();
    for (session_id, parent_id) in parent_ids {
        if let Some(parent_id) = parent_id {
            related_ids.extend([session_id, parent_id]);
        }
    }
    related_ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::types::{
        AgentStatus, AgentWait, BG_RUN_PENDING_TASK_MARKER, MAIN_THREAD_AGENT_KEY, TmuxInfo,
        WaitTarget,
    };
    use crate::commands::agent::watch_web::blockers::{SessionBlockerKind, SessionBlockerState};
    use crate::infra::tq::{
        TqGithubLink, TqSubtask, TqTaskDetails, TqTaskSearchResult, TqTaskSummary,
    };
    use crate::shared::config::{
        AgentStatusConfig, AgentStatusState, AgentWorkTypeColor, AgentWorkTypeConfig,
        AgentWorkTypeMarkerConfig, AgentWorkTypeNamedColor,
    };
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, StatusCode};
    use chrono::TimeZone;
    use rstest::{fixture, rstest};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    #[rstest]
    fn pull_request_view_exposes_the_close_time() {
        let view = session_pull_request_view(&SessionPullRequestInfo {
            owner: "example-org".to_string(),
            repo: "example-repo".to_string(),
            progress: crate::infra::github::PrProgressInfo {
                pull_request: crate::infra::github::PrInfo {
                    number: 41,
                    title: "closed pull request".to_string(),
                    state: PrState::Closed,
                    url: "https://example.com/pull/41".to_string(),
                    merged_at: None,
                },
                ci_state: PrCiState::Unknown,
                head_sha: None,
                mergeable: None,
                closed_at: Some(Utc.timestamp_opt(1_000, 0).unwrap()),
                ready_to_merge_since: None,
            },
            from_cwd_branch: false,
        });

        assert_eq!(
            serde_json::to_value(view).unwrap(),
            serde_json::json!({
                "number": 41,
                "owner": "example-org",
                "repo": "example-repo",
                "title": "closed pull request",
                "url": "https://example.com/pull/41",
                "headSha": null,
                "state": "Closed",
                "ciState": "Unknown",
                "isCurrentBranch": false,
                "closedAt": "1970-01-01T00:16:40Z",
            }),
        );
    }

    fn session(status: SessionStatus) -> Session {
        Session {
            launch_id: None,
            session_id: "session".to_string(),
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/workspace/project"),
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
    fn snapshot_pending_marker_marks_the_session_as_background() {
        let tasks_root = tempfile::tempdir().expect("task registry directory should be created");
        let session_id = "fixture-session-with-pending-task";
        let task_id = "00000000-0000-4000-8000-000000000001";
        let session_dir = tasks_root
            .path()
            .join(crate::shared::hex::encode(session_id.as_bytes()));
        std::fs::create_dir_all(&session_dir).expect("session task directory should be created");
        std::fs::write(
            session_dir.join(format!("{task_id}.pending")),
            serde_json::to_vec(&serde_json::json!({
                "parent_pid": std::process::id(),
                "worker_pid": null,
                "command_pid": null,
            }))
            .expect("task marker should serialize"),
        )
        .expect("task marker should be written");
        let mut pending_session = session(SessionStatus::Stopped);
        pending_session.session_id = session_id.to_owned();
        let mut sessions = vec![Arc::new(pending_session)];

        include_pending_status_for_snapshot(&mut sessions, tasks_root.path());

        assert_eq!(
            (sessions[0].status, sessions[0].display_status()),
            (SessionStatus::Stopped, DisplayStatus::Background),
        );
    }

    #[rstest]
    #[case::two_tasks(
        &["00000000-0000-4000-8000-000000000001", "00000000-0000-4000-8000-000000000002"],
        2
    )]
    #[case::unreadable_registry(&["not-a-task-id"], 1)]
    fn snapshot_counts_registry_tasks(#[case] task_ids: &[&str], #[case] expected: usize) {
        let tasks_root = tempfile::tempdir().expect("task registry directory should be created");
        let session_id = "fixture-session-with-counted-tasks";
        let session_dir = tasks_root
            .path()
            .join(crate::shared::hex::encode(session_id.as_bytes()));
        std::fs::create_dir_all(&session_dir).expect("session task directory should be created");
        for task_id in task_ids {
            std::fs::write(
                session_dir.join(format!("{task_id}.pending")),
                serde_json::to_vec(&serde_json::json!({
                    "parent_pid": std::process::id(),
                    "worker_pid": null,
                    "command_pid": null,
                }))
                .expect("task marker should serialize"),
            )
            .expect("task marker should be written");
        }
        let mut pending_session = session(SessionStatus::Stopped);
        pending_session.session_id = session_id.to_owned();
        let mut sessions = vec![Arc::new(pending_session)];

        let counts = include_pending_status_for_snapshot(&mut sessions, tasks_root.path());

        assert_eq!(counts, HashMap::from([(session_id.to_owned(), expected)]));
    }

    #[test]
    fn snapshot_without_pending_markers_does_not_create_registry_lock() {
        let tasks_root = tempfile::tempdir().expect("task registry directory should be created");
        let mut session = session(SessionStatus::Stopped);
        session.session_id = "fixture-session-without-pending-task".to_owned();
        session.read_at = Some(session.updated_at);
        let mut sessions = vec![Arc::new(session)];

        include_pending_status_for_snapshot(&mut sessions, tasks_root.path());

        assert_eq!(
            (
                sessions[0].status,
                sessions[0].display_status(),
                tasks_root.path().join(".lock").exists(),
            ),
            (SessionStatus::Stopped, DisplayStatus::Stopped, false),
        );
    }

    #[derive(Clone)]
    struct TestSessionSource {
        revision: i64,
        sessions: Vec<Session>,
        all_sessions: Vec<Session>,
        closed_session_ids: HashSet<String>,
        archived_ancestors: HashMap<String, Session>,
        web_states: Vec<store::WatchWebSessionState>,
        title_by_id: HashMap<String, String>,
        repo_by_id: HashMap<String, String>,
        unanswered_proposal_titles: HashMap<String, String>,
        unanswered_todo_titles: HashMap<String, String>,
        folded_todo_summaries: HashMap<String, FoldedTodoSummary>,
        folded_todos: Vec<store::IncompleteAgentTodo>,
        registry_task_counts: HashMap<String, usize>,
        pending_card_revisions: HashMap<String, String>,
        task_links: HashMap<String, Vec<LinkedSessionTask>>,
        task_updated_at: HashMap<String, DateTime<Utc>>,
        task_priorities: HashMap<String, Option<i32>>,
        task_priority_order: HashMap<String, usize>,
        task_projects: HashMap<String, String>,
        task_blockers: HashMap<String, Vec<SessionBlockerView>>,
        until_done_results: HashMap<String, store::WatchWebUntilDoneResult>,
        until_done_needs_action: HashSet<String>,
        until_done_state_error: bool,
        wait_task_details: HashMap<String, TqTaskDetails>,
        wait_task_search_results: Vec<TqTaskSearchResult>,
        wait_task_search_queries: Arc<Mutex<Vec<String>>>,
        wait_task_summaries: Vec<TqTaskSummary>,
        wait_task_summary_error: bool,
        pull_requests: HashMap<String, Vec<SessionPullRequestInfo>>,
        session_revisions: HashMap<String, i64>,
        session_store_dir: Option<PathBuf>,
        agent_response_timestamps: HashMap<String, DateTime<Utc>>,
        title_reads: Arc<Mutex<Vec<String>>>,
        timestamp_reads: Arc<Mutex<Vec<String>>>,
        work_types: HashMap<String, AgentWorkTypeConfig>,
        work_type_fallback: Option<AgentWorkTypeMarkerConfig>,
        agent_statuses: HashMap<String, AgentStatusConfig>,
        message_loaders: super::super::messages::RouteLoaders,
        vibe_config: Arc<Config>,
        question_preview_error: bool,
        question_preview_reads: Arc<Mutex<Vec<String>>>,
        now: DateTime<Utc>,
    }

    impl SessionSource for TestSessionSource {
        async fn load_snapshot(&self) -> anyhow::Result<SessionSnapshot> {
            let (revision, session_revisions, pending_card_revisions) =
                match self.session_store_dir.as_deref() {
                    Some(sessions_dir) => {
                        let read_store = store::WatchWebReadStore::open(sessions_dir);
                        let visible_session_ids = self
                            .all_sessions
                            .iter()
                            .map(|session| session.session_id.clone())
                            .collect::<Vec<_>>();
                        let proposals =
                            read_store.unanswered_agent_proposals(&visible_session_ids)?;
                        let todos = read_store.incomplete_agent_todos(&visible_session_ids)?;
                        (
                            read_store.session_store_revision()?,
                            read_store.session_revisions_by_session()?,
                            build_pending_card_revisions(&proposals, &todos),
                        )
                    }
                    None => (
                        self.revision,
                        self.session_revisions.clone(),
                        self.pending_card_revisions.clone(),
                    ),
                };
            let agent_config = AgentConfig {
                work_types: self.work_types.clone(),
                work_type_fallback: self.work_type_fallback.clone(),
                statuses: self.agent_statuses.clone(),
                ..AgentConfig::default()
            };
            let work_type_views_by_id = work_type_views_by_session_id(
                &agent_config,
                &HashMap::new(),
                self.all_sessions.iter().map(|session| SessionWorkType {
                    session_id: &session.session_id,
                    cwd: &session.cwd,
                    work_type: session.work_type.as_deref(),
                }),
                &self.repo_by_id,
            );
            Ok(SessionSnapshot {
                revision,
                sessions: self.sessions.iter().cloned().map(Arc::new).collect(),
                all_sessions: self.all_sessions.iter().cloned().map(Arc::new).collect(),
                closed_session_ids: self.closed_session_ids.clone(),
                web_states: self.web_states.clone(),
                repo_by_id: self.repo_by_id.clone(),
                work_type_views_by_id,
                session_revisions,
                unanswered_proposal_titles: self.unanswered_proposal_titles.clone(),
                unanswered_todo_titles: self.unanswered_todo_titles.clone(),
                stored_waiting_items: {
                    let created_at = Utc.timestamp_opt(1_000, 0).unwrap();
                    let proposals = self
                        .unanswered_proposal_titles
                        .iter()
                        .map(|(id, title)| {
                            let body = serde_json::json!({ "title": title, "options": [] });
                            (id.clone(), 1, body.to_string(), created_at)
                        })
                        .collect::<Vec<_>>();
                    let todos = self
                        .unanswered_todo_titles
                        .iter()
                        .map(|(id, title)| store::IncompleteAgentTodo {
                            session_id: id.clone(),
                            seq: 1,
                            title: title.clone(),
                            detail: None,
                            folded: false,
                            added_folded: false,
                            created_at,
                        })
                        .collect::<Vec<_>>();
                    stored_waiting_items(&proposals, &todos)?
                },
                folded_todo_summaries: self.folded_todo_summaries.clone(),
                folded_todo_waiting_items: folded_todo_waiting_items(&self.folded_todos),
                registry_task_counts: self.registry_task_counts.clone(),
                pending_card_revisions,
                agent_config,
                vibe_config: self.vibe_config.clone(),
                vibe_ancestor_loader: {
                    let archived_ancestors = self.archived_ancestors.clone();
                    Arc::new(move |session_id| Ok(archived_ancestors.get(session_id).cloned()))
                },
            })
        }

        async fn resolve_session_titles(
            &self,
            sessions: &[Session],
        ) -> anyhow::Result<HashMap<String, String>> {
            self.title_reads
                .lock()
                .expect("title read lock should not be poisoned")
                .extend(sessions.iter().map(|session| session.session_id.clone()));
            Ok(sessions
                .iter()
                .filter_map(|session| {
                    self.title_by_id
                        .get(&session.session_id)
                        .map(|title| (session.session_id.clone(), title.clone()))
                })
                .collect())
        }

        async fn agent_response_timestamps(
            &self,
            session_ids: &[String],
        ) -> anyhow::Result<HashMap<String, DateTime<Utc>>> {
            self.timestamp_reads
                .lock()
                .expect("timestamp read lock should not be poisoned")
                .extend(session_ids.iter().cloned());
            Ok(session_ids
                .iter()
                .filter_map(|session_id| {
                    self.agent_response_timestamps
                        .get(session_id)
                        .map(|timestamp| (session_id.clone(), *timestamp))
                })
                .collect())
        }

        async fn question_previews(
            &self,
            sessions: &[Session],
        ) -> anyhow::Result<HashMap<String, String>> {
            self.question_preview_reads
                .lock()
                .unwrap()
                .extend(sessions.iter().map(|session| session.session_id.clone()));
            if self.question_preview_error {
                return Err(anyhow::anyhow!("synthetic question preview failure"));
            }
            let sessions = sessions.to_vec();
            let loaders = self.message_loaders.clone();
            tokio::task::spawn_blocking(move || question_previews(&sessions, &loaders)).await?
        }

        async fn permission_requests(
            &self,
            sessions: &[Session],
        ) -> HashMap<String, store::PermissionRequestData> {
            load_permission_requests(sessions, &self.message_loaders)
        }

        async fn fetch_task_metadata(&self, _sessions: &[Session]) -> SessionTaskMetadata {
            SessionTaskMetadata {
                links: self.task_links.clone(),
                updated_at: self.task_updated_at.clone(),
                priorities: self.task_priorities.clone(),
                priority_order: self.task_priority_order.clone(),
                task_projects: self.task_projects.clone(),
                task_project_ids: HashMap::new(),
                project_names: HashMap::new(),
                github_links: HashMap::new(),
                blockers: self.task_blockers.clone(),
                refreshed_task_ids: None,
                task_details_refresh_failed: false,
            }
        }

        async fn fetch_task_metadata_with_fresh_blocker_ids(
            &self,
            sessions: &[Session],
        ) -> (SessionTaskMetadata, HashSet<String>) {
            let metadata = self.fetch_task_metadata(sessions).await;
            let fresh_task_ids = metadata.blockers.keys().cloned().collect();
            (metadata, fresh_task_ids)
        }

        async fn until_done_state(&self, session_ids: &[String]) -> anyhow::Result<UntilDoneState> {
            if self.until_done_state_error {
                anyhow::bail!("synthetic until-done state failure");
            }
            let session_ids = session_ids
                .iter()
                .map(String::as_str)
                .collect::<HashSet<_>>();
            Ok(UntilDoneState {
                results: self
                    .until_done_results
                    .iter()
                    .filter(|(session_id, _)| session_ids.contains(session_id.as_str()))
                    .map(|(session_id, result)| (session_id.clone(), result.clone()))
                    .collect(),
                needs_action: self
                    .until_done_needs_action
                    .iter()
                    .filter(|session_id| session_ids.contains(session_id.as_str()))
                    .cloned()
                    .collect(),
            })
        }

        async fn fetch_pull_requests(
            &self,
            _sessions: &[Session],
            _task_metadata: &SessionTaskMetadata,
        ) -> HashMap<String, Vec<SessionPullRequestInfo>> {
            self.pull_requests.clone()
        }

        fn fetch_wait_task_details<'a>(
            &'a self,
            task_id: &'a str,
        ) -> impl Future<Output = anyhow::Result<TqTaskDetails>> + Send + 'a {
            let details = self.wait_task_details.get(task_id).cloned();
            async move { details.ok_or_else(|| anyhow::anyhow!("fixture task details are unavailable")) }
        }

        fn search_wait_tasks<'a>(
            &'a self,
            query: &'a str,
        ) -> impl Future<Output = anyhow::Result<Vec<TqTaskSearchResult>>> + Send + 'a {
            let query = query.to_string();
            let queries = Arc::clone(&self.wait_task_search_queries);
            let results = self.wait_task_search_results.clone();
            async move {
                queries
                    .lock()
                    .expect("wait search query lock should not be poisoned")
                    .push(query);
                Ok(results)
            }
        }

        fn fetch_wait_task_summaries(
            &self,
            task_ids: &HashSet<String>,
        ) -> impl Future<Output = anyhow::Result<Vec<TqTaskSummary>>> + Send + '_ {
            let should_fail = self.wait_task_summary_error;
            let summaries = self
                .wait_task_summaries
                .iter()
                .filter(|task| task_ids.contains(&task.id))
                .cloned()
                .collect::<Vec<_>>();
            async move {
                if should_fail {
                    anyhow::bail!("fixture wait task summary lookup failed")
                }
                Ok(summaries)
            }
        }

        fn now(&self) -> DateTime<Utc> {
            self.now
        }
    }

    #[derive(Clone)]
    struct UpdatingTestSessionSource {
        source: TestSessionSource,
        snapshot_count: Arc<AtomicUsize>,
        resolved_proposal_session_id: Option<String>,
    }

    impl SessionSource for UpdatingTestSessionSource {
        async fn load_snapshot(&self) -> anyhow::Result<SessionSnapshot> {
            let mut snapshot = self.source.load_snapshot().await?;
            if self.snapshot_count.fetch_add(1, Ordering::Relaxed) > 0 {
                snapshot.revision += 1;
                snapshot.agent_config.work_types.insert(
                    "fixture-work-type".to_string(),
                    AgentWorkTypeConfig {
                        icon: "code".to_string(),
                        color: AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Cyan),
                        nav_label: Some("Synthetic label".to_string()),
                        persistent: false,
                    },
                );
                snapshot.work_type_views_by_id.insert(
                    "child-session".to_string(),
                    SessionWorkTypeView {
                        nav_label: Some("Synthetic label".to_string()),
                        display: Some(WorkTypeDisplayView {
                            icon: "code".to_string(),
                            color: None,
                        }),
                    },
                );
                snapshot
                    .sessions
                    .retain(|session| session.session_id != "removed-session");
                snapshot
                    .all_sessions
                    .retain(|session| session.session_id != "removed-session");
                snapshot
                    .session_revisions
                    .insert("child-session".to_string(), 1);
                if let Some(session_id) = &self.resolved_proposal_session_id {
                    snapshot.unanswered_proposal_titles.remove(session_id);
                    snapshot.stored_waiting_items.remove(session_id);
                    snapshot.pending_card_revisions.remove(session_id);
                }
            }
            Ok(snapshot)
        }

        async fn resolve_session_titles(
            &self,
            sessions: &[Session],
        ) -> anyhow::Result<HashMap<String, String>> {
            self.source.resolve_session_titles(sessions).await
        }

        async fn agent_response_timestamps(
            &self,
            session_ids: &[String],
        ) -> anyhow::Result<HashMap<String, DateTime<Utc>>> {
            self.source.agent_response_timestamps(session_ids).await
        }

        async fn fetch_task_metadata(&self, sessions: &[Session]) -> SessionTaskMetadata {
            self.source.fetch_task_metadata(sessions).await
        }

        async fn question_previews(
            &self,
            sessions: &[Session],
        ) -> anyhow::Result<HashMap<String, String>> {
            self.source.question_previews(sessions).await
        }

        async fn fetch_pull_requests(
            &self,
            sessions: &[Session],
            task_metadata: &SessionTaskMetadata,
        ) -> HashMap<String, Vec<SessionPullRequestInfo>> {
            self.source
                .fetch_pull_requests(sessions, task_metadata)
                .await
        }

        fn fetch_wait_task_details<'a>(
            &'a self,
            task_id: &'a str,
        ) -> impl Future<Output = anyhow::Result<TqTaskDetails>> + Send + 'a {
            self.source.fetch_wait_task_details(task_id)
        }

        fn search_wait_tasks<'a>(
            &'a self,
            query: &'a str,
        ) -> impl Future<Output = anyhow::Result<Vec<TqTaskSearchResult>>> + Send + 'a {
            self.source.search_wait_tasks(query)
        }

        fn fetch_wait_task_summaries(
            &self,
            task_ids: &HashSet<String>,
        ) -> impl Future<Output = anyhow::Result<Vec<TqTaskSummary>>> + Send + '_ {
            self.source.fetch_wait_task_summaries(task_ids)
        }

        fn now(&self) -> DateTime<Utc> {
            self.source.now()
                + chrono::Duration::seconds(self.snapshot_count.load(Ordering::Relaxed) as i64)
        }
    }

    #[fixture]
    fn source() -> TestSessionSource {
        let mut child_session = session(SessionStatus::Stopped);
        child_session.session_id = "child-session".to_string();
        child_session.tmux_info = Some(TmuxInfo {
            session_name: "example-session".to_string(),
            window_name: "example-window".to_string(),
            window_index: 0,
            pane_id: "%1".to_string(),
            socket_path: None,
        });
        child_session.updated_at = Utc.timestamp_opt(1_000, 0).unwrap();
        child_session.last_message = Some("last message".to_string());
        child_session.ancestor_session_ids = vec!["parent-session".to_string()];
        child_session.pr_context = Some(crate::commands::agent::types::SessionPrContext {
            owner: "example-org".to_string(),
            repo: "example-repo".to_string(),
            branch: "feature-example".to_string(),
            worktree_path: None,
            checklist_item_id: None,
        });
        child_session.created_pr_urls =
            vec!["https://github.com/example-org/example-repo/pull/43".to_string()];
        let pull_request_context = child_session
            .pr_context
            .clone()
            .expect("fixture has a pull request context");

        let mut parent = session(SessionStatus::Ended);
        parent.session_id = "parent-session".to_string();
        parent.ancestor_session_ids.clear();
        parent.updated_at = Utc.timestamp_opt(900, 0).unwrap();

        TestSessionSource {
            revision: 7,
            sessions: vec![child_session.clone()],
            all_sessions: vec![child_session, parent],
            closed_session_ids: HashSet::new(),
            archived_ancestors: HashMap::new(),
            web_states: vec![store::WatchWebSessionState {
                session_id: "child-session".to_string(),
                later_until: Some(Utc.timestamp_opt(4_700, 0).unwrap()),
                activity_snapshot: Some(Utc.timestamp_opt(1_000, 0).unwrap()),
                until_activity: false,
                blocker_later_disabled: false,
                until_done_task_id: None,
                until_done_targets: None,
                until_done_registered_at: None,
                is_today: true,
                compacting_started_at: None,
                compaction_estimate_seconds: None,
                restart_when_idle: false,
                primary_task_id: None,
            }],
            title_by_id: HashMap::from([
                ("child-session".to_string(), "child title".to_string()),
                ("parent-session".to_string(), "parent title".to_string()),
            ]),
            repo_by_id: HashMap::from([
                (
                    "child-session".to_string(),
                    "example-org/example-repo".to_string(),
                ),
                (
                    "parent-session".to_string(),
                    "example-org/parent-repository".to_string(),
                ),
            ]),
            unanswered_proposal_titles: HashMap::new(),
            unanswered_todo_titles: HashMap::new(),
            folded_todo_summaries: HashMap::new(),
            folded_todos: Vec::new(),
            registry_task_counts: HashMap::new(),
            pending_card_revisions: HashMap::new(),
            task_links: HashMap::from([
                (
                    "child-session".to_string(),
                    vec![LinkedSessionTask {
                        task_id: "task-id".to_string(),
                        task_number: 17,
                        task_title: "task title".to_string(),
                        parent_task_id: None,
                        is_closed: false,
                    }],
                ),
                (
                    "parent-session".to_string(),
                    vec![LinkedSessionTask {
                        task_id: "parent-task-id".to_string(),
                        task_number: 18,
                        task_title: "parent task".to_string(),
                        parent_task_id: None,
                        is_closed: false,
                    }],
                ),
            ]),
            task_updated_at: HashMap::new(),
            task_priorities: HashMap::from([("task-id".to_string(), Some(1))]),
            task_priority_order: HashMap::from([("task-id".to_string(), 0)]),
            task_projects: HashMap::from([
                ("parent-task-id".to_string(), "parent project".to_string()),
                ("task-id".to_string(), "task project".to_string()),
            ]),
            task_blockers: HashMap::new(),
            until_done_results: HashMap::new(),
            until_done_needs_action: HashSet::new(),
            until_done_state_error: false,
            wait_task_details: HashMap::new(),
            wait_task_search_results: Vec::new(),
            wait_task_search_queries: Arc::default(),
            wait_task_summaries: Vec::new(),
            wait_task_summary_error: false,
            pull_requests: HashMap::from([(
                "child-session".to_string(),
                vec![
                    SessionPullRequestInfo {
                        owner: pull_request_context.owner,
                        repo: pull_request_context.repo,
                        progress: crate::infra::github::PrProgressInfo {
                            pull_request: crate::infra::github::PrInfo {
                                number: 42,
                                title: "example pull request".to_string(),
                                state: PrState::Open,
                                url: "https://example.com/pull/42".to_string(),
                                merged_at: None,
                            },
                            ci_state: PrCiState::Failed,
                            head_sha: Some("fixture-head".to_string()),
                            mergeable: Some(crate::infra::github::PrMergeableState::Conflicting),
                            closed_at: None,
                            ready_to_merge_since: None,
                        },
                        from_cwd_branch: true,
                    },
                    SessionPullRequestInfo {
                        owner: "example-org".to_string(),
                        repo: "example-repo".to_string(),
                        progress: crate::infra::github::PrProgressInfo {
                            pull_request: crate::infra::github::PrInfo {
                                number: 43,
                                title: "submitted pull request".to_string(),
                                state: PrState::Open,
                                url: "https://example.com/pull/43".to_string(),
                                merged_at: None,
                            },
                            ci_state: PrCiState::Successful,
                            head_sha: Some("submitted-head".to_string()),
                            mergeable: None,
                            closed_at: None,
                            ready_to_merge_since: None,
                        },
                        from_cwd_branch: false,
                    },
                ],
            )]),
            session_revisions: HashMap::new(),
            session_store_dir: None,
            agent_response_timestamps: HashMap::new(),
            title_reads: Arc::default(),
            timestamp_reads: Arc::default(),
            work_types: HashMap::new(),
            work_type_fallback: None,
            agent_statuses: HashMap::new(),
            message_loaders: super::super::messages::RouteLoaders::new(
                |_| Ok(Vec::new()),
                |_| Ok(Vec::new()),
                |_, _| Ok(()),
                |_| Ok(Vec::new()),
            ),
            vibe_config: Arc::new(Config::default()),
            question_preview_error: false,
            question_preview_reads: Arc::default(),
            now: Utc.timestamp_opt(1_100, 0).unwrap(),
        }
    }

    #[rstest]
    fn ignores_cards_for_sessions_absent_from_snapshot_before_decoding_proposals() {
        let created_at = Utc.timestamp_opt(1_000, 0).unwrap();
        let visible_proposal = (
            "fixture-visible-session".to_string(),
            1,
            r#"{"title":"Visible choice","summary":null,"options":[]}"#.to_string(),
            created_at,
        );
        let visible_todo = store::IncompleteAgentTodo {
            session_id: "fixture-visible-session".to_string(),
            seq: 1,
            title: "Visible follow-up".to_string(),
            detail: None,
            folded: false,
            added_folded: false,
            created_at,
        };
        let visible_session_ids = HashSet::from(["fixture-visible-session"]);

        let actual = visible_pending_cards(
            vec![
                visible_proposal.clone(),
                (
                    "fixture-archived-session".to_string(),
                    1,
                    "invalid proposal body".to_string(),
                    created_at,
                ),
            ],
            vec![
                visible_todo.clone(),
                store::IncompleteAgentTodo {
                    session_id: "fixture-archived-session".to_string(),
                    seq: 1,
                    title: "Archived follow-up".to_string(),
                    detail: None,
                    folded: false,
                    added_folded: false,
                    created_at,
                },
            ],
            &visible_session_ids,
        )
        .expect("visible pending cards should load");

        assert_eq!(
            actual,
            (
                vec![visible_proposal],
                vec![visible_todo],
                HashMap::from([(
                    "fixture-visible-session".to_string(),
                    "Visible choice".to_string(),
                )]),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn sessions_feed_exposes_blockers_and_waiting_count_after_activity(
        mut source: TestSessionSource,
    ) {
        source.sessions[0].updated_at = Utc.timestamp_opt(2_000, 0).unwrap();
        source.all_sessions[0] = source.sessions[0].clone();
        source.web_states[0].later_until = None;
        source.web_states[0].activity_snapshot = Some(Utc.timestamp_opt(1_000, 0).unwrap());
        source.web_states[0].until_activity = true;
        source.web_states[0].until_done_task_id = Some("task-id".to_string());
        source.web_states[0].until_done_targets = Some(vec![
            "sample-task-id".to_string(),
            "https://github.com/sample-org/demo-repo/pull/18".to_string(),
        ]);
        source.task_blockers.insert(
            "task-id".to_string(),
            vec![
                SessionBlockerView {
                    kind: SessionBlockerKind::TqTask,
                    title: "Sample prerequisite".to_string(),
                    url: None,
                    state: SessionBlockerState::Waiting,
                    condition: None,
                    references: vec!["sample-task-id".to_string()],
                },
                SessionBlockerView {
                    kind: SessionBlockerKind::GithubPullRequest,
                    title: "Sample change".to_string(),
                    url: Some("https://github.com/sample-org/demo-repo/pull/18".to_string()),
                    state: SessionBlockerState::Failed,
                    condition: None,
                    references: vec!["https://github.com/sample-org/demo-repo/pull/18".to_string()],
                },
            ],
        );

        let mut expected = expected_response(
            "later",
            None,
            true,
            ExpectedSessionDetails {
                kind: Some("Stopped"),
                category_when_not_later: "needs_action",
                is_paused: false,
                unread: true,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:33:20Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["blockers"] = serde_json::json!([
            {"kind": "tq_task", "title": "Sample prerequisite", "state": "waiting"},
            {
                "kind": "github_pull_request",
                "title": "Sample change",
                "url": "https://github.com/sample-org/demo-repo/pull/18",
                "state": "failed"
            }
        ]);
        expected["sessions"][0]["waitingForBlockerCount"] = serde_json::json!(1);
        expected["sessions"][0]["untilDone"] = serde_json::json!({
            "waiting": true,
            "taskId": "task-id",
            "targets": [
                {
                    "id": "sample-task-id",
                    "kind": "tq_task",
                    "reference": "sample-task-id",
                    "title": "Sample prerequisite",
                    "url": null,
                    "state": "waiting"
                },
                {
                    "id": "https://github.com/sample-org/demo-repo/pull/18",
                    "kind": "github_pull_request",
                    "reference": "https://github.com/sample-org/demo-repo/pull/18",
                    "title": "Sample change",
                    "url": "https://github.com/sample-org/demo-repo/pull/18",
                    "state": "failed"
                }
            ]
        });

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    fn old_todo(source: &mut TestSessionSource) {
        source
            .unanswered_todo_titles
            .insert("child-session".to_string(), "Check the page".to_string());
    }

    fn old_proposal(source: &mut TestSessionSource) {
        source
            .unanswered_proposal_titles
            .insert("child-session".to_string(), "Sample proposal".to_string());
    }

    fn user_status(source: &mut TestSessionSource, set_at: Option<i64>) {
        source.sessions[0].agent_status = Some(AgentStatus {
            kind: "fixture_user_status".to_string(),
            note: "Check the sample page.".to_string(),
            set_at: set_at.map(|seconds| Utc.timestamp_opt(seconds, 0).unwrap()),
            wait: None,
        });
        source.agent_statuses.insert(
            "fixture_user_status".to_string(),
            AgentStatusConfig {
                state: AgentStatusState::User,
            },
        );
    }

    fn permission_wait(source: &mut TestSessionSource) {
        source.sessions[0]
            .pending_permission_agent_ids
            .insert(MAIN_THREAD_AGENT_KEY.to_string());
    }

    /// What `Interrupt` leaves behind while a subagent still waits for a permission.
    fn subagent_permission_wait(source: &mut TestSessionSource) {
        let session = &mut source.sessions[0];
        session.status = SessionStatus::WaitingInput;
        session.status_after_permission = Some(SessionStatus::Stopped);
        session
            .pending_permission_agent_ids
            .insert("fixture-agent".to_string());
    }

    fn crit_review(source: &mut TestSessionSource) {
        source.sessions[0].status = SessionStatus::WaitingInput;
        source.sessions[0].crit_urls = vec!["http://127.0.0.1:6000".to_string()];
    }

    fn question_wait(source: &mut TestSessionSource) {
        source.sessions[0].current_tool_name = Some("AskUserQuestion".to_string());
    }

    fn plan_wait(source: &mut TestSessionSource) {
        source.sessions[0].current_tool_name = Some("ExitPlanMode".to_string());
    }

    fn failure(source: &mut TestSessionSource) {
        source.sessions[0].status = SessionStatus::Failed;
    }

    fn until_done_later(
        source: &mut TestSessionSource,
        registered_at: Option<i64>,
        activity_snapshot: i64,
    ) {
        let at = |seconds| Utc.timestamp_opt(seconds, 0).unwrap();
        let state = &mut source.web_states[0];
        state.later_until = None;
        state.activity_snapshot = Some(at(activity_snapshot));
        state.until_done_task_id = Some("task-id".to_string());
        state.until_done_targets = Some(vec!["sample-task-id".to_string()]);
        state.until_done_registered_at = registered_at.map(at);
        source.task_blockers.insert(
            "task-id".to_string(),
            vec![SessionBlockerView {
                kind: SessionBlockerKind::TqTask,
                title: "Sample prerequisite".to_string(),
                url: None,
                state: SessionBlockerState::Waiting,
                condition: None,
                references: vec!["sample-task-id".to_string()],
            }],
        );
    }

    /// `category` and `categoryWhenNotLater` of the fixture's session.
    async fn session_categories(mut source: TestSessionSource) -> serde_json::Value {
        source.all_sessions[0] = source.sessions[0].clone();
        let (_, response) = sessions_response(source).await;
        let session = &response["sessions"][0];
        serde_json::json!([session["category"], session["categoryWhenNotLater"]])
    }

    fn start_turn(source: &mut TestSessionSource) {
        source.sessions[0].status = SessionStatus::Running;
    }

    fn leave_background_task(source: &mut TestSessionSource) {
        source.sessions[0]
            .pending_bg_task_ids
            .insert("fixture-bg".to_string());
    }

    fn leave_subagent(source: &mut TestSessionSource) {
        source.sessions[0]
            .pending_agent_task_ids
            .insert("fixture-agent".to_string());
    }

    fn pause(source: &mut TestSessionSource) {
        source.sessions[0].status = SessionStatus::Paused;
    }

    fn end(source: &mut TestSessionSource) {
        source.sessions[0].status = SessionStatus::Ended;
    }

    fn register_wait(source: &mut TestSessionSource) {
        source.sessions[0].agent_status = Some(AgentStatus {
            kind: "external_wait".to_string(),
            note: "waiting for an external build".to_string(),
            set_at: None,
            wait: None,
        });
        source.agent_statuses.insert(
            "external_wait".to_string(),
            AgentStatusConfig {
                state: AgentStatusState::Waiting,
            },
        );
    }

    fn leave_later(source: &mut TestSessionSource) {
        source.web_states[0].later_until = None;
    }

    fn ask_permission(source: &mut TestSessionSource) {
        source.sessions[0].status = SessionStatus::WaitingInput;
        permission_wait(source);
    }

    // The fixture's session is stopped and in Later unless a change says otherwise.
    #[rstest]
    #[case::running(&[leave_later, start_turn], "in_progress", "working", false, 0, 0)]
    #[case::running_with_work(&[leave_later, start_turn, leave_background_task], "in_progress", "working", false, 1, 0)]
    #[case::running_with_a_proposal(&[leave_later, start_turn, old_proposal], "needs_action", "working", false, 0, 0)]
    #[case::running_in_later(&[start_turn as fn(&mut TestSessionSource)], "later", "working", false, 0, 0)]
    #[case::stopped(&[leave_later as fn(&mut TestSessionSource)], "needs_action", "stopped", false, 0, 0)]
    #[case::stopped_with_a_background_task(&[leave_later, leave_background_task], "waiting", "stopped", true, 1, 0)]
    #[case::stopped_with_a_subagent(&[leave_later, leave_subagent], "waiting", "stopped", true, 0, 1)]
    #[case::registered_wait(&[leave_later, register_wait], "waiting", "waiting", false, 0, 0)]
    #[case::registered_wait_with_work(&[leave_later, register_wait, leave_background_task], "waiting", "waiting", true, 1, 0)]
    #[case::stopped_with_work_and_a_proposal(&[leave_later, leave_background_task, old_proposal], "needs_action", "stopped", false, 1, 0)]
    #[case::stopped_with_work_in_later(&[leave_background_task as fn(&mut TestSessionSource)], "later", "stopped", true, 1, 0)]
    #[case::permission_prompt(&[leave_later, ask_permission], "needs_action", "stopped", false, 0, 0)]
    #[case::failed(&[leave_later, failure], "needs_action", "stopped", false, 0, 0)]
    #[case::paused(&[leave_later, pause], "done", "stopped", false, 0, 0)]
    #[case::paused_with_a_registered_wait(&[leave_later, pause, register_wait], "waiting", "waiting", false, 0, 0)]
    #[case::ended(&[leave_later, end], "done", "stopped", false, 0, 0)]
    #[tokio::test]
    async fn sessions_feed_says_working_only_while_the_turn_runs(
        mut source: TestSessionSource,
        #[case] changes: &[fn(&mut TestSessionSource)],
        #[case] category: &str,
        #[case] activity_status: &str,
        #[case] waiting_for_background_tasks: bool,
        #[case] background_tasks: usize,
        #[case] subagents: usize,
    ) {
        for change in changes {
            change(&mut source);
        }
        source.all_sessions[0] = source.sessions[0].clone();
        let running_task_counts = if background_tasks + subagents == 0 {
            serde_json::Value::Null
        } else {
            serde_json::json!({ "backgroundTasks": background_tasks, "subagents": subagents })
        };

        let (_, response) = sessions_response(source).await;
        let session = &response["sessions"][0];

        assert_eq!(
            serde_json::json!([
                session["category"],
                session["activityStatus"],
                session["waitingForBackgroundTasks"],
                session["runningTaskCounts"],
            ]),
            serde_json::json!([
                category,
                activity_status,
                waiting_for_background_tasks,
                running_task_counts,
            ]),
        );
    }

    // The fixture's session was last updated at 1000, when its to-dos and proposals were made too.
    #[rstest]
    #[case::todo_from_before(old_todo, Some(1_050), 1_000, "later")]
    #[case::todo_from_after(old_todo, Some(950), 1_000, "needs_action")]
    #[case::proposal_from_before(old_proposal, Some(1_050), 1_000, "later")]
    #[case::proposal_from_after(old_proposal, Some(950), 1_000, "needs_action")]
    #[case::unrecorded_registration_and_older_todo(old_todo, None, 1_000, "later")]
    #[case::unrecorded_registration_and_newer_todo(old_todo, None, 900, "needs_action")]
    #[case::status_from_before(|source: &mut TestSessionSource| user_status(source, Some(1_000)), Some(1_050), 900, "later")]
    #[case::status_from_after(|source: &mut TestSessionSource| user_status(source, Some(1_060)), Some(1_050), 1_000, "needs_action")]
    #[case::undated_status_without_activity(|source: &mut TestSessionSource| user_status(source, None), Some(950), 1_000, "later")]
    #[case::undated_status_with_activity(|source: &mut TestSessionSource| user_status(source, None), Some(1_050), 900, "needs_action")]
    #[case::permission_without_activity(permission_wait, Some(950), 1_000, "later")]
    #[case::permission_with_activity(permission_wait, Some(1_050), 900, "needs_action")]
    #[case::question_with_activity(question_wait, Some(1_050), 900, "needs_action")]
    #[case::plan_with_activity(plan_wait, Some(1_050), 900, "needs_action")]
    #[case::failure_with_activity(failure, Some(1_050), 900, "needs_action")]
    #[case::crit_review(crit_review, Some(950), 900, "later")]
    #[tokio::test]
    async fn until_done_later_returns_only_for_what_was_asked_after_registration(
        mut source: TestSessionSource,
        #[case] ask: fn(&mut TestSessionSource),
        #[case] registered_at: Option<i64>,
        #[case] activity_snapshot: i64,
        #[case] expected: &str,
    ) {
        until_done_later(&mut source, registered_at, activity_snapshot);
        ask(&mut source);

        assert_eq!(
            session_categories(source).await,
            serde_json::json!([expected, "needs_action"]),
        );
    }

    /// The record an `Interrupt` hook leaves: a stopped turn with nothing new to read.
    fn interrupted(source: &mut TestSessionSource) {
        let session = &mut source.sessions[0];
        session.status = SessionStatus::Stopped;
        session.read_at = Some(session.updated_at);
    }

    #[rstest]
    #[case::with_a_background_task(
        |source: &mut TestSessionSource| {
            source.sessions[0].pending_bg_task_ids.insert("fixture-bg".to_string());
        },
        "waiting"
    )]
    #[case::with_a_subagent(
        |source: &mut TestSessionSource| {
            source.sessions[0].pending_agent_task_ids.insert("fixture-agent".to_string());
        },
        "waiting"
    )]
    #[case::with_nothing_left(|_: &mut TestSessionSource| {}, "needs_action")]
    #[case::with_a_proposal_and_a_subagent(
        |source: &mut TestSessionSource| {
            old_proposal(source);
            source.sessions[0].pending_agent_task_ids.insert("fixture-agent".to_string());
        },
        "needs_action"
    )]
    #[case::with_a_todo_and_a_background_task(
        |source: &mut TestSessionSource| {
            old_todo(source);
            source.sessions[0].pending_bg_task_ids.insert("fixture-bg".to_string());
        },
        "needs_action"
    )]
    #[tokio::test]
    async fn interrupted_session_is_categorized_by_what_is_left(
        mut source: TestSessionSource,
        #[case] left: fn(&mut TestSessionSource),
        #[case] expected: &str,
    ) {
        source.web_states[0].later_until = None;
        interrupted(&mut source);
        left(&mut source);

        assert_eq!(
            session_categories(source).await,
            serde_json::json!([expected, expected]),
        );
    }

    #[rstest]
    #[case::nothing_new(|_: &mut TestSessionSource| {}, "later")]
    #[case::new_proposal(old_proposal, "needs_action")]
    #[case::new_todo(old_todo, "needs_action")]
    #[case::new_subagent_permission_request(subagent_permission_wait, "needs_action")]
    #[tokio::test]
    async fn interrupted_until_done_session_returns_to_later_unless_asked_since(
        mut source: TestSessionSource,
        #[case] ask: fn(&mut TestSessionSource),
        #[case] expected: &str,
    ) {
        until_done_later(&mut source, Some(950), 900);
        interrupted(&mut source);
        ask(&mut source);

        assert_eq!(
            session_categories(source).await,
            serde_json::json!([expected, "needs_action"]),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_later_keeps_a_running_session_with_a_new_user_status(
        mut source: TestSessionSource,
    ) {
        until_done_later(&mut source, Some(1_050), 900);
        user_status(&mut source, Some(1_060));
        source.sessions[0].status = SessionStatus::Running;

        assert_eq!(
            session_categories(source).await,
            serde_json::json!(["later", "in_progress"]),
        );
    }

    #[rstest]
    #[case::started_before(1_000_000_000_000, "later")]
    #[case::started_after(1_060_000_000_000, "needs_action")]
    #[case::start_unrecorded(0, "needs_action")]
    #[tokio::test]
    async fn until_done_later_returns_for_a_draft_review_started_after_registration(
        mut source: TestSessionSource,
        #[case] started_at_nanos: i64,
        #[case] expected: &str,
    ) {
        until_done_later(&mut source, Some(1_050), 1_000);
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("fixture-draft.md");
        std::fs::write(&path, "fixture").unwrap();
        let _lock = crate::shared::human_in_the_loop::LockGuard::acquire(&path).unwrap();
        source.sessions[0].status = SessionStatus::Running;
        source.sessions[0].pending_human_review_ids.insert(format!(
            "fixture-review\0v2\0{started_at_nanos}\0{}\0",
            path.display()
        ));

        assert_eq!(
            session_categories(source).await,
            serde_json::json!([expected, "in_progress"]),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn sessions_feed_exposes_resolved_targets_until_the_event_handler_resumes_the_session(
        mut source: TestSessionSource,
    ) {
        let target = "https://github.com/sample-org/sample-repo/issues/18".to_string();
        source.web_states[0].later_until = None;
        source.web_states[0].activity_snapshot = Some(Utc.timestamp_opt(900, 0).unwrap());
        source.web_states[0].until_activity = false;
        source.web_states[0].until_done_task_id = Some("task-id".to_string());
        source.web_states[0].until_done_targets = Some(vec![target.clone()]);
        source.task_blockers.insert(
            "task-id".to_string(),
            vec![
                SessionBlockerView {
                    kind: SessionBlockerKind::GithubIssue,
                    title: "Resolved issue".to_string(),
                    url: Some(target.clone()),
                    state: SessionBlockerState::Resolved,
                    condition: None,
                    references: vec![target.clone()],
                },
                SessionBlockerView {
                    kind: SessionBlockerKind::TqTask,
                    title: "Unrelated task prerequisite".to_string(),
                    url: None,
                    state: SessionBlockerState::Waiting,
                    condition: None,
                    references: vec!["unrelated-task-id".to_string(), "52".to_string()],
                },
            ],
        );
        let (status, response) = sessions_response(source).await;
        let mut expected = expected_response(
            "needs_action",
            None,
            true,
            ExpectedSessionDetails {
                kind: Some("Stopped"),
                category_when_not_later: "needs_action",
                is_paused: false,
                unread: true,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["blockers"] = serde_json::json!([
            {
                "kind": "github_issue",
                "title": "Resolved issue",
                "url": target.clone(),
                "state": "resolved"
            },
            {
                "kind": "tq_task",
                "title": "Unrelated task prerequisite",
                "state": "waiting"
            }
        ]);
        expected["sessions"][0]["waitingForBlockerCount"] = serde_json::json!(1);
        expected["sessions"][0]["untilDone"] = serde_json::json!({
            "waiting": true,
            "taskId": "task-id",
            "targets": [{
                "id": target.clone(),
                "kind": "github_issue",
                "reference": target.clone(),
                "title": "Resolved issue",
                "url": target.clone(),
                "state": "resolved"
            }]
        });

        assert_eq!((status, response), (StatusCode::OK, expected));
    }

    #[rstest]
    #[case::running_turn(SessionStatus::Running, "in_progress", "in_progress", None, None)]
    #[case::stopped_turn(
        SessionStatus::Stopped,
        "needs_action",
        "needs_action",
        Some("Stopped"),
        Some("Stopped")
    )]
    #[tokio::test]
    async fn sessions_feed_only_promotes_persistent_until_done_failure_after_turn_ends(
        mut source: TestSessionSource,
        #[case] session_status: SessionStatus,
        #[case] category: &str,
        #[case] category_when_not_later: &str,
        #[case] waiting_item: Option<&str>,
        #[case] kind: Option<&str>,
    ) {
        let target = store::WatchWebUntilDoneTarget {
            id: "https://github.com/sample-org/sample-repo/pull/18".to_owned(),
            kind: "github_pull_request".to_owned(),
            reference: "https://github.com/sample-org/sample-repo/pull/18".to_owned(),
            title: "Sample change".to_owned(),
            url: Some("https://github.com/sample-org/sample-repo/pull/18".to_owned()),
            state: "failed".to_owned(),
            condition: None,
        };
        source.sessions[0].status = session_status;
        source.all_sessions[0].status = session_status;
        source.web_states[0].later_until = None;
        source
            .until_done_needs_action
            .insert("child-session".to_owned());
        source.until_done_results.insert(
            "child-session".to_owned(),
            store::WatchWebUntilDoneResult {
                outcome: store::WatchWebUntilDoneOutcome::Failed,
                task_id: "task-id".to_owned(),
                targets: vec![target],
                occurred_at: Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
                reason: Some("Sample change was closed without merging".to_owned()),
            },
        );

        let (response_status, response) = sessions_response(source).await;
        let mut expected = expected_response(
            category,
            None,
            true,
            ExpectedSessionDetails {
                kind,
                category_when_not_later,
                is_paused: false,
                unread: session_status != SessionStatus::Running,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["untilDoneNeedsAction"] = serde_json::json!(true);
        expected["sessions"][0]["untilDoneResult"] = serde_json::json!({
            "outcome": "failed",
            "taskId": "task-id",
            "targets": [{
                "id": "https://github.com/sample-org/sample-repo/pull/18",
                "kind": "github_pull_request",
                "reference": "https://github.com/sample-org/sample-repo/pull/18",
                "title": "Sample change",
                "url": "https://github.com/sample-org/sample-repo/pull/18",
                "state": "failed"
            }],
            "occurredAt": "2023-11-14T22:13:20Z",
            "reason": "Sample change was closed without merging"
        });
        if let Some(waiting_item) = waiting_item {
            expected["sessions"][0]["waitingItems"] = waiting_since_last_activity(waiting_item);
        }

        assert_eq!((response_status, response), (StatusCode::OK, expected));
    }

    #[rstest]
    #[case::proposal("proposal", "Choose a sample direction", "Proposal")]
    #[case::todo("todo", "Write a sample summary", "Todo")]
    #[tokio::test]
    async fn sessions_feed_keeps_pending_cards_actionable_during_persistent_until_done_failure(
        mut source: TestSessionSource,
        #[case] card_kind: &str,
        #[case] title: &str,
        #[case] expected_kind: &str,
    ) {
        source.sessions[0].status = SessionStatus::Running;
        source.all_sessions[0].status = SessionStatus::Running;
        source.web_states[0].later_until = None;
        source
            .until_done_needs_action
            .insert("child-session".to_owned());
        match card_kind {
            "proposal" => source
                .unanswered_proposal_titles
                .insert("child-session".to_owned(), title.to_owned()),
            "todo" => source
                .unanswered_todo_titles
                .insert("child-session".to_owned(), title.to_owned()),
            _ => unreachable!(),
        };

        let mut expected = expected_response(
            "needs_action",
            None,
            true,
            ExpectedSessionDetails {
                kind: Some(expected_kind),
                category_when_not_later: "needs_action",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["activityStatus"] = serde_json::json!("working");
        expected["sessions"][0]["preview"] = serde_json::json!(title);
        expected["sessions"][0]["untilDoneNeedsAction"] = serde_json::json!(true);
        expected["sessions"][0]["waitingItems"] =
            serde_json::json!([stored_waiting_item(expected_kind, title)]);

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    fn submitted_pr_does_not_replace_current_branch_pr(source: TestSessionSource) {
        let submitted_prs = source
            .pull_requests
            .get("child-session")
            .expect("child session has pull requests")
            .iter()
            .filter(|pull_request| !pull_request.from_cwd_branch)
            .cloned()
            .collect::<Vec<_>>();

        assert_eq!(current_branch_pull_request(&submitted_prs), None);
    }

    async fn sessions_response(source: TestSessionSource) -> (StatusCode, serde_json::Value) {
        let router = Router::new().nest("/api", router_with_source(source));
        let (status, mut response) = sessions_request(&router, "/api/sessions").await;
        if let Some(object) = response.as_object_mut() {
            object.remove("mode");
            object.remove("token");
        }
        (status, response)
    }

    #[rstest]
    #[tokio::test]
    async fn only_the_session_list_tells_since_when_a_pull_request_is_ready_to_merge(
        mut source: TestSessionSource,
    ) {
        let (_, mut expected) = sessions_response(source.clone()).await;
        let pull_requests = expected["sessions"][0]["pullRequests"].clone();
        expected["sessions"][0]["pullRequests"][1]["readyToMergeSince"] =
            serde_json::json!("1970-01-01T00:16:40Z");
        if let Some(infos) = source.pull_requests.get_mut("child-session") {
            infos[1].progress.ready_to_merge_since = Utc.timestamp_opt(1_000, 0).single();
        }

        let referenced = referenced::lookup(&source, &["child-session".to_string()], true)
            .await
            .expect("references should load");
        let referenced = serde_json::to_value(referenced).expect("views should serialize");

        assert_eq!(
            (
                sessions_response(source).await,
                referenced[0]["pullRequests"].clone(),
            ),
            ((StatusCode::OK, expected), pull_requests),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn sessions_feed_omits_until_done_state_when_loading_it_fails(
        mut source: TestSessionSource,
    ) {
        source
            .until_done_needs_action
            .insert("child-session".to_owned());
        source.until_done_results.insert(
            "child-session".to_owned(),
            store::WatchWebUntilDoneResult {
                outcome: store::WatchWebUntilDoneOutcome::Failed,
                task_id: "task-id".to_owned(),
                targets: Vec::new(),
                occurred_at: Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
                reason: Some("Fixture target failed".to_owned()),
            },
        );
        let mut fallback_source = source.clone();
        fallback_source.until_done_needs_action.clear();
        fallback_source.until_done_results.clear();
        let expected = sessions_response(fallback_source).await;
        source.until_done_state_error = true;

        assert_eq!(sessions_response(source).await, expected);
    }

    #[rstest]
    #[case::worktree_session(Some("/workspace/example-worktree"))]
    #[case::non_worktree_session(None)]
    #[tokio::test]
    async fn sessions_feed_includes_worktree_path_for_worktree_sessions(
        mut source: TestSessionSource,
        #[case] worktree_path: Option<&str>,
    ) {
        if let Some(worktree_path) = worktree_path {
            source.sessions[0]
                .pr_context
                .as_mut()
                .expect("fixture session has a worktree context")
                .worktree_path = Some(worktree_path.to_string());
        } else {
            source.sessions[0].pr_context = None;
        }
        source.all_sessions[0] = source.sessions[0].clone();

        let mut expected = expected_response(
            "later",
            Some("1970-01-01T01:18:20Z"),
            true,
            ExpectedSessionDetails {
                kind: Some("Stopped"),
                category_when_not_later: "needs_action",
                is_paused: false,
                unread: true,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        if worktree_path.is_none() {
            expected["sessions"][0]["branch"] = serde_json::Value::Null;
        }
        expected["sessions"][0]["worktreePath"] = serde_json::json!(worktree_path);

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected),);
    }

    #[rstest]
    #[case::explicit(true, false, true, serde_json::json!({ "mode": "enabled" }))]
    #[case::explicit_under_an_enabled_parent(
        true,
        true,
        true,
        serde_json::json!({ "mode": "enabled", "parentTitle": "Parent title" })
    )]
    #[case::inherited(
        false,
        true,
        true,
        serde_json::json!({ "mode": "inherited", "parentTitle": "Parent title" })
    )]
    #[case::disabled(false, false, true, serde_json::json!({ "mode": "disabled" }))]
    #[case::repository_disabled(true, false, false, serde_json::json!({ "mode": "repo_disabled" }))]
    #[tokio::test]
    async fn sessions_feed_reports_vibe_state(
        mut source: TestSessionSource,
        #[case] explicit: bool,
        #[case] launched_with_vibe: bool,
        #[case] repo_vibe_allowed: bool,
        #[case] vibe_mode: serde_json::Value,
    ) {
        source.vibe_config = Arc::new(if repo_vibe_allowed {
            serde_yaml::from_str(indoc::indoc! {"
                orgs:
                  example-org:
                    vibe: true
            "})
            .unwrap()
        } else {
            Config::default()
        });
        source.sessions[0].vibe_enabled = explicit;
        source.sessions[0].launched_with_vibe = launched_with_vibe;
        source.sessions[0].status = SessionStatus::Running;
        source.all_sessions[0] = source.sessions[0].clone();
        source.all_sessions[1].vibe_enabled = true;
        source.all_sessions[1].label = Some("Parent title".to_string());
        source.web_states[0].later_until = None;
        let mut expected = expected_response(
            "in_progress",
            None,
            true,
            ExpectedSessionDetails {
                kind: None,
                category_when_not_later: "in_progress",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["vibeMode"] = vibe_mode;

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[case::user_prompt_is_latest(Some(990), Some(950), 110)]
    #[case::agent_response_is_latest(Some(900), Some(970), 130)]
    #[case::created_at_fallback(None, None, 400)]
    #[case::rewind_creation_beats_inherited_prompt(Some(600), None, 400)]
    #[tokio::test]
    async fn sessions_route_elapsed_uses_latest_conversation_activity(
        mut source: TestSessionSource,
        #[case] prompted_at: Option<i64>,
        #[case] responded_at: Option<i64>,
        #[case] elapsed_seconds: u64,
    ) {
        source.sessions[0].status = SessionStatus::Running;
        source.sessions[0].created_at = Utc.timestamp_opt(700, 0).unwrap();
        source.sessions[0].updated_at = Utc.timestamp_opt(1_080, 0).unwrap();
        source.sessions[0].last_prompted_at =
            prompted_at.map(|timestamp| Utc.timestamp_opt(timestamp, 0).unwrap());
        source.all_sessions[0] = source.sessions[0].clone();
        source.web_states[0].later_until = None;
        source.web_states[0].is_today = false;
        if let Some(responded_at) = responded_at {
            source.agent_response_timestamps.insert(
                "child-session".to_string(),
                Utc.timestamp_opt(responded_at, 0).unwrap(),
            );
        }
        let expected = expected_response(
            "in_progress",
            None,
            false,
            ExpectedSessionDetails {
                kind: None,
                category_when_not_later: "in_progress",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:18:00Z",
                elapsed_seconds,
                can_open_in_terminal: true,
            },
        );

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn sessions_feed_reads_titles_and_response_times_only_for_included_sessions(
        mut source: TestSessionSource,
    ) {
        let mut old_ended_session = session(SessionStatus::Ended);
        old_ended_session.session_id = "old-ended-session".to_string();
        old_ended_session.updated_at = Utc.timestamp_opt(800, 0).unwrap();
        source.all_sessions.push(old_ended_session);
        source
            .title_by_id
            .insert("old-ended-session".to_string(), "old title".to_string());
        source.unanswered_proposal_titles.insert(
            "fixture-archived-session".to_string(),
            "Archived choice".to_string(),
        );
        source.unanswered_todo_titles.insert(
            "fixture-archived-session".to_string(),
            "Archived follow-up".to_string(),
        );
        source.agent_response_timestamps.insert(
            "child-session".to_string(),
            Utc.timestamp_opt(1_050, 0).unwrap(),
        );
        source.agent_response_timestamps.insert(
            "old-ended-session".to_string(),
            Utc.timestamp_opt(1_099, 0).unwrap(),
        );
        let title_reads = Arc::clone(&source.title_reads);
        let timestamp_reads = Arc::clone(&source.timestamp_reads);

        let expected = expected_response(
            "later",
            Some("1970-01-01T01:18:20Z"),
            true,
            ExpectedSessionDetails {
                kind: None,
                category_when_not_later: "needs_action",
                is_paused: false,
                unread: true,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 50,
                can_open_in_terminal: true,
            },
        );
        let (status, response) = sessions_response(source).await;

        assert_eq!(
            (
                status,
                response,
                title_reads
                    .lock()
                    .expect("title read lock should not be poisoned")
                    .clone(),
                timestamp_reads
                    .lock()
                    .expect("timestamp read lock should not be poisoned")
                    .clone(),
            ),
            (
                StatusCode::OK,
                expected,
                vec!["child-session".to_string(), "parent-session".to_string()],
                vec!["child-session".to_string()],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn sessions_feed_reports_inherited_vibe_from_archived_ancestor(
        mut source: TestSessionSource,
    ) {
        source.vibe_config = Arc::new(
            serde_yaml::from_str(indoc::indoc! {"
                orgs:
                  example-org:
                    vibe: true
            "})
            .unwrap(),
        );
        source.sessions[0].launched_with_vibe = true;
        source.sessions[0].status = SessionStatus::Running;
        source.all_sessions[0] = source.sessions[0].clone();
        let mut archived_ancestor = source.all_sessions.remove(1);
        archived_ancestor.vibe_enabled = true;
        archived_ancestor.label = Some("Parent title".to_string());
        archived_ancestor.archived_at = Some(Utc.timestamp_opt(900, 0).unwrap());
        source
            .archived_ancestors
            .insert(archived_ancestor.session_id.clone(), archived_ancestor);
        source.web_states[0].later_until = None;

        let mut expected = expected_response(
            "in_progress",
            None,
            true,
            ExpectedSessionDetails {
                kind: None,
                category_when_not_later: "in_progress",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["vibeMode"] = serde_json::json!({
            "mode": "inherited",
            "parentTitle": "Parent title",
        });

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn sessions_feed_includes_the_launch_id(mut source: TestSessionSource) {
        source.sessions[0].launch_id = Some("launch-fixture".to_string());
        source.sessions[0].status = SessionStatus::Running;
        source.web_states[0].later_until = None;
        let mut expected = expected_response(
            "in_progress",
            None,
            true,
            ExpectedSessionDetails {
                kind: None,
                category_when_not_later: "in_progress",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["launchId"] = serde_json::json!("launch-fixture");

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    fn referenced_task_view() -> serde_json::Value {
        serde_json::json!({
            "id": "task-id",
            "number": 17,
            "title": "task title",
            "priority": 1,
            "priorityOrder": 0,
            "isClosed": false,
        })
    }

    #[rstest]
    #[case::after_tq_and_github_answer(
        true,
        referenced_task_view(),
        serde_json::json!([referenced_task_view()]),
        "task project"
    )]
    #[case::from_what_is_cached(
        false,
        serde_json::Value::Null,
        serde_json::json!([]),
        "example-org/closed-repository"
    )]
    #[tokio::test]
    async fn references_return_list_items_for_recorded_sessions_only(
        mut source: TestSessionSource,
        #[case] wait: bool,
        #[case] task: serde_json::Value,
        #[case] tasks: serde_json::Value,
        #[case] project: &str,
    ) {
        let mut closed = session(SessionStatus::Ended);
        closed.session_id = "closed-session".to_string();
        source.all_sessions.push(closed);
        source
            .closed_session_ids
            .insert("closed-session".to_string());
        source
            .title_by_id
            .insert("closed-session".to_string(), "closed title".to_string());
        source.repo_by_id.insert(
            "closed-session".to_string(),
            "example-org/closed-repository".to_string(),
        );
        source.unanswered_todo_titles.insert(
            "closed-session".to_string(),
            "Review a sample task".to_string(),
        );
        source.agent_response_timestamps.insert(
            "closed-session".to_string(),
            Utc.timestamp_opt(1_050, 0).unwrap(),
        );
        source.task_links.insert(
            "closed-session".to_string(),
            vec![LinkedSessionTask {
                task_id: "task-id".to_string(),
                task_number: 17,
                task_title: "task title".to_string(),
                parent_task_id: None,
                is_closed: false,
            }],
        );

        let views = referenced::lookup(
            &source,
            &["CLOSED-SESSION".to_string(), "unknown-session".to_string()],
            wait,
        )
        .await
        .expect("references should load");
        let title_reads = source.title_reads.lock().unwrap().clone();
        let timestamp_reads = source.timestamp_reads.lock().unwrap().clone();

        let mut expected = serde_json::json!([{
            "id": "closed-session",
            "engine": "claude",
            "workType": null,
            "workTypeNavLabel": null,
            "workTypeDisplay": null,
            "category": "needs_action",
            "kind": "Todo",
            "title": "closed title",
            "preview": "Review a sample task",
            "readAt": null,
            "elapsedSeconds": 50,
            "task": task,
            "repo": "example-org/closed-repository",
            "isPaused": false,
            "activityStatus": "stopped",
            "waitingReason": null,
            "waitingForBackgroundTasks": false,
            "categoryWhenNotLater": "needs_action",
            "updatedAt": "1970-01-01T00:16:40Z",
            "unread": false,
            "tasks": tasks,
            "branch": null,
            "worktreePath": null,
            "canOpenInTerminal": false,
            "project": project,
            "parent": null,
            "hasSessionTree": false,
            "ancestorSessionIds": [],
            "launchId": null,
            "pullRequest": null,
            "pullRequests": [],
            "critUrl": null,
            "isWaitingForCritReview": false,
            "laterUntil": null,
            "isToday": false,
        }]);
        // Set apart to keep `json!` under the macro recursion limit.
        expected[0]["vibeMode"] = serde_json::json!({ "mode": "repo_disabled" });
        expected[0]["isEnded"] = serde_json::json!(true);
        expected[0]["isClosed"] = serde_json::json!(true);
        expected[0]["untilDone"] = serde_json::json!({ "waiting": false, "targets": [] });
        let preview_reads = source.question_preview_reads.lock().unwrap().clone();
        assert_eq!(
            (
                serde_json::to_value(views).expect("views should serialize"),
                preview_reads,
                title_reads,
                timestamp_reads,
            ),
            (
                expected,
                Vec::<String>::new(),
                vec!["closed-session".to_string()],
                vec!["closed-session".to_string()],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn sessions_feed_exposes_pending_restart_when_idle(mut source: TestSessionSource) {
        source.sessions[0].status = SessionStatus::Running;
        source.web_states[0].later_until = None;
        source.web_states[0].restart_when_idle = true;
        let mut expected = expected_response(
            "in_progress",
            None,
            true,
            ExpectedSessionDetails {
                kind: None,
                category_when_not_later: "in_progress",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["restartWhenIdle"] = serde_json::json!(true);

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn codex_background_run_uses_shared_display_status_in_the_sessions_feed(
        mut source: TestSessionSource,
    ) {
        source.sessions[0].engine = Engine::Codex;
        source.sessions[0]
            .pending_bg_task_ids
            .insert(crate::commands::agent::types::BG_RUN_PENDING_TASK_MARKER.to_owned());
        source.all_sessions[0] = source.sessions[0].clone();
        source.web_states[0].later_until = None;
        let mut expected = expected_response(
            "waiting",
            None,
            true,
            ExpectedSessionDetails {
                kind: None,
                category_when_not_later: "waiting",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "codex",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["waitingForBackgroundTasks"] = serde_json::json!(true);

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[case::claude_tasks_only(
        &["fixture-bash-task"],
        &[],
        0,
        serde_json::json!({"backgroundTasks": 1, "subagents": 0})
    )]
    #[case::registry_tasks_only(
        &[BG_RUN_PENDING_TASK_MARKER],
        &[],
        2,
        serde_json::json!({"backgroundTasks": 2, "subagents": 0})
    )]
    #[case::claude_and_registry_tasks(
        &["fixture-bash-task", BG_RUN_PENDING_TASK_MARKER],
        &[],
        1,
        serde_json::json!({"backgroundTasks": 2, "subagents": 0})
    )]
    #[case::with_subagents(
        &["fixture-bash-task"],
        &["fixture-agent-a", "fixture-agent-b"],
        0,
        serde_json::json!({"backgroundTasks": 1, "subagents": 2})
    )]
    #[case::nothing_running(&[], &[], 0, serde_json::Value::Null)]
    #[tokio::test]
    async fn sessions_feed_counts_what_closing_would_stop(
        mut source: TestSessionSource,
        #[case] bg_task_ids: &[&str],
        #[case] agent_task_ids: &[&str],
        #[case] registry_task_count: usize,
        #[case] expected: serde_json::Value,
    ) {
        let session = &mut source.sessions[0];
        session.pending_bg_task_ids = bg_task_ids.iter().map(|id| (*id).to_owned()).collect();
        session.pending_agent_task_ids = agent_task_ids.iter().map(|id| (*id).to_owned()).collect();
        source
            .registry_task_counts
            .insert(session.session_id.clone(), registry_task_count);

        let (_, response) = sessions_response(source).await;

        assert_eq!(response["sessions"][0]["runningTaskCounts"], expected);
    }

    fn write_transcript(records: &[serde_json::Value]) -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let transcript_path = directory.path().join("transcript.jsonl");
        let mut transcript = Vec::new();
        for record in records {
            transcript.extend(serde_json::to_vec(record).unwrap());
            transcript.push(b'\n');
        }
        std::fs::write(&transcript_path, transcript).unwrap();
        (directory, transcript_path)
    }

    async fn sessions_request(router: &Router, uri: &str) -> (StatusCode, serde_json::Value) {
        let response = router
            .clone()
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let value = serde_json::from_slice::<serde_json::Value>(&body).unwrap();
        (status, value)
    }

    #[rstest]
    #[tokio::test]
    async fn wait_candidates_route_returns_task_details_and_child_session_tasks(
        mut source: TestSessionSource,
    ) {
        let mut child_session = session(SessionStatus::Stopped);
        child_session.session_id = "nested-session".to_string();
        child_session.ancestor_session_ids =
            vec!["parent-session".to_string(), "child-session".to_string()];
        source.all_sessions.push(child_session);
        source.task_links.insert(
            "nested-session".to_string(),
            vec![LinkedSessionTask {
                task_id: "task-nested".to_string(),
                task_number: 21,
                task_title: "Inspect a sample result".to_string(),
                parent_task_id: None,
                is_closed: false,
            }],
        );
        source.wait_task_details.insert(
            "task-id".to_string(),
            TqTaskDetails {
                id: "task-id".to_string(),
                number: 17,
                blocked_by: Vec::new(),
                blocked_by_github_refs: Vec::new(),
                github_blockers: Vec::new(),
                github_links: vec![
                    TqGithubLink {
                        id: "link-1".to_string(),
                        kind: Some("pull_request".to_string()),
                        owner: Some("fictional-team".to_string()),
                        repo: Some("paper-boat".to_string()),
                        number: Some(82),
                        title: Some("Ship an imaginary release".to_string()),
                        url: Some(
                            "https://github.com/fictional-team/paper-boat/pull/82".to_string(),
                        ),
                        state: Some("open".to_string()),
                    },
                    TqGithubLink {
                        id: "link-2".to_string(),
                        kind: Some("issue".to_string()),
                        owner: Some("example-owner".to_string()),
                        repo: Some("sample-repository".to_string()),
                        number: Some(31),
                        title: Some("Track a sample concern".to_string()),
                        url: Some(
                            "https://github.com/example-owner/sample-repository/issues/31"
                                .to_string(),
                        ),
                        state: Some("open".to_string()),
                    },
                ],
                subtasks: vec![TqSubtask {
                    id: "task-subtask".to_string(),
                    number: 18,
                    title: "Complete a sample step".to_string(),
                    status: "completed".to_string(),
                }],
            },
        );
        source.wait_task_summaries = vec![
            TqTaskSummary {
                id: "task-nested".to_string(),
                number: 21,
                title: "Inspect a sample result".to_string(),
                status: Some("in_progress".to_string()),
                status_reason: None,
                updated_at: None,
                priority: Some(2),
                labels: Vec::new(),
                project_id: None,
                github_links: Vec::new(),
            },
            TqTaskSummary {
                id: "task-subtask".to_string(),
                number: 18,
                title: "Complete a sample step".to_string(),
                status: Some("todo".to_string()),
                status_reason: None,
                updated_at: None,
                priority: Some(1),
                labels: Vec::new(),
                project_id: None,
                github_links: Vec::new(),
            },
        ];
        source.pull_requests.insert(
            "child-session".to_string(),
            vec![SessionPullRequestInfo {
                owner: "fictional-team".to_string(),
                repo: "paper-boat".to_string(),
                progress: crate::infra::github::PrProgressInfo {
                    pull_request: crate::infra::github::PrInfo {
                        number: 82,
                        title: "Ship an imaginary release".to_string(),
                        state: PrState::Open,
                        url: "https://github.com/fictional-team/paper-boat/pull/82".to_string(),
                        merged_at: None,
                    },
                    ci_state: PrCiState::InProgress,
                    head_sha: None,
                    mergeable: None,
                    closed_at: None,
                    ready_to_merge_since: None,
                },
                from_cwd_branch: false,
            }],
        );
        let router = Router::new().nest("/api", router_with_source(source));

        assert_eq!(
            sessions_request(&router, "/api/sessions/child-session/wait-candidates",).await,
            (
                StatusCode::OK,
                serde_json::json!({
                    "related": [
                        {
                            "kind": "task",
                            "reference": "task-subtask",
                            "title": "Complete a sample step",
                            "state": "completed",
                            "isResolved": true,
                            "number": 18,
                            "priority": 1,
                            "parentTaskNumber": 17,
                        },
                        {
                            "kind": "pull_request",
                            "reference": "https://github.com/fictional-team/paper-boat/pull/82",
                            "title": "Ship an imaginary release",
                            "state": "open",
                            "isResolved": false,
                            "number": 82,
                            "repository": "paper-boat",
                            "ciState": "InProgress",
                        },
                        {
                            "kind": "issue",
                            "reference": "https://github.com/example-owner/sample-repository/issues/31",
                            "title": "Track a sample concern",
                            "state": "open",
                            "isResolved": false,
                            "number": 31,
                            "repository": "sample-repository",
                        },
                        {
                            "kind": "task",
                            "reference": "task-nested",
                            "title": "Inspect a sample result",
                            "state": "in_progress",
                            "isResolved": false,
                            "number": 21,
                            "priority": 2,
                        },
                    ],
                    "search": [],
                }),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn wait_candidates_route_returns_search_results_for_the_query(
        mut source: TestSessionSource,
    ) {
        source.wait_task_details.insert(
            "task-id".to_string(),
            TqTaskDetails {
                id: "task-id".to_string(),
                number: 17,
                blocked_by: Vec::new(),
                blocked_by_github_refs: Vec::new(),
                github_blockers: Vec::new(),
                github_links: Vec::new(),
                subtasks: Vec::new(),
            },
        );
        source.wait_task_search_results = vec![
            TqTaskSearchResult {
                id: "task-id".to_string(),
                number: 17,
                title: "task title".to_string(),
                status: "todo".to_string(),
            },
            TqTaskSearchResult {
                id: "task-search".to_string(),
                number: 22,
                title: "Find a sample task".to_string(),
                status: "todo".to_string(),
            },
        ];
        let router = Router::new().nest("/api", router_with_source(source.clone()));

        let response = sessions_request(
            &router,
            "/api/sessions/child-session/wait-candidates?q=%20sample%20",
        )
        .await;
        let received_queries = source
            .wait_task_search_queries
            .lock()
            .expect("wait search query lock should not be poisoned")
            .clone();

        assert_eq!(
            (response, received_queries),
            (
                (
                    StatusCode::OK,
                    serde_json::json!({
                        "related": [],
                        "search": [{
                            "kind": "task",
                            "reference": "task-search",
                            "title": "Find a sample task",
                            "state": "todo",
                            "isResolved": false,
                            "number": 22,
                        }],
                    }),
                ),
                vec!["sample".to_string()],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn wait_candidates_route_keeps_candidates_when_task_summaries_fail(
        mut source: TestSessionSource,
    ) {
        let mut candidate_session = session(SessionStatus::Stopped);
        candidate_session.session_id = "wait-candidate-summary-error".to_string();
        source.all_sessions.push(candidate_session);
        source.wait_task_summary_error = true;
        source.wait_task_search_results = vec![TqTaskSearchResult {
            id: "task-search-result".to_string(),
            number: 29,
            title: "Review a sample dependency".to_string(),
            status: "todo".to_string(),
        }];
        let router = Router::new().nest("/api", router_with_source(source));

        assert_eq!(
            sessions_request(
                &router,
                "/api/sessions/wait-candidate-summary-error/wait-candidates?q=sample",
            )
            .await,
            (
                StatusCode::OK,
                serde_json::json!({
                    "related": [],
                    "search": [{
                        "kind": "task",
                        "reference": "task-search-result",
                        "title": "Review a sample dependency",
                        "state": "todo",
                        "isResolved": false,
                        "number": 29,
                    }],
                }),
            ),
        );
    }

    async fn session_delta(
        router: &Router,
        token: &str,
    ) -> (StatusCode, String, Vec<String>, serde_json::Value) {
        let (status, mut response) =
            sessions_request(router, &format!("/api/sessions?since={token}")).await;
        let next_token = response["token"].as_str().unwrap().to_string();
        let updated_session_ids = response["updatedSessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|session| session["id"].as_str().unwrap().to_string())
            .collect();
        response.as_object_mut().unwrap().remove("token");
        (status, next_token, updated_session_ids, response)
    }

    async fn session_tree_response(
        source: TestSessionSource,
        session_id: &str,
    ) -> (StatusCode, serde_json::Value) {
        let response = Router::new()
            .nest("/api", router_with_source(source))
            .oneshot(
                Request::builder()
                    .uri(format!("/api/sessions/{session_id}/tree"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let value = serde_json::from_slice::<serde_json::Value>(&body).unwrap();
        (status, value)
    }

    fn expected_child_tree(vibe_mode: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "revision": 7,
            "sessions": [{
                "id": "child-session",
                "parentId": null,
                "engine": "claude",
                "workType": null,
                "workTypeNavLabel": null,
                "workTypeDisplay": null,
                "category": "later",
                "isActive": true,
                "kind": "Stopped",
                "title": "child title",
                "preview": "last message",
                "readAt": null,
                "elapsedSeconds": 100,
                "task": {
                    "id": "task-id",
                    "number": 17,
                    "title": "task title",
                    "priority": 1,
                    "priorityOrder": 0,
                    "isClosed": false,
                },
                "repo": "example-org/example-repo",
                "vibeMode": vibe_mode,
                "pullRequest": { "number": 42, "state": "Open" },
                "pullRequests": [
                    { "number": 42, "state": "Open" },
                    { "number": 43, "state": "Open" },
                ],
            }],
        })
    }

    #[tokio::test]
    async fn session_tree_route_excludes_ended_ancestors_and_keeps_active_session_data() {
        let source = source();
        let title_reads = Arc::clone(&source.title_reads);
        let timestamp_reads = Arc::clone(&source.timestamp_reads);
        let (status, tree) = session_tree_response(source, "child-session").await;

        assert_eq!(
            (
                status,
                tree,
                title_reads
                    .lock()
                    .expect("title read lock should not be poisoned")
                    .clone(),
                timestamp_reads
                    .lock()
                    .expect("timestamp read lock should not be poisoned")
                    .clone(),
            ),
            (
                StatusCode::OK,
                expected_child_tree(serde_json::json!({ "mode": "repo_disabled" })),
                vec!["child-session".to_string()],
                Vec::<String>::new(),
            ),
        );
    }

    #[rstest]
    #[case::configured_work_type(
        Some("sample-role"),
        serde_json::json!("Sample roles"),
        serde_json::json!({ "icon": "code", "color": "#0c2238" })
    )]
    #[case::fallback_without_work_type(
        None,
        serde_json::Value::Null,
        serde_json::json!({ "icon": "ellipsis", "color": null })
    )]
    #[tokio::test]
    async fn session_tree_route_resolves_work_type_label_and_display(
        #[case] work_type: Option<&str>,
        #[case] expected_nav_label: serde_json::Value,
        #[case] expected_display: serde_json::Value,
    ) {
        let mut source = source();
        source.sessions[0].work_type = work_type.map(str::to_string);
        source.all_sessions[0] = source.sessions[0].clone();
        source.work_types = HashMap::from([(
            "sample-role".to_string(),
            AgentWorkTypeConfig {
                icon: "code".to_string(),
                color: AgentWorkTypeColor::Rgb([12, 34, 56]),
                nav_label: Some("Sample roles".to_string()),
                persistent: false,
            },
        )]);
        source.work_type_fallback = Some(AgentWorkTypeMarkerConfig {
            icon: "ellipsis".to_string(),
            color: AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Gray),
        });

        let (status, tree) = session_tree_response(source, "child-session").await;

        let mut expected = expected_child_tree(serde_json::json!({ "mode": "repo_disabled" }));
        expected["sessions"][0]["workType"] = serde_json::json!(work_type);
        expected["sessions"][0]["workTypeNavLabel"] = expected_nav_label;
        expected["sessions"][0]["workTypeDisplay"] = expected_display;

        assert_eq!((status, tree), (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn session_tree_route_includes_folded_todo_summaries_for_stopped_sessions(
        mut source: TestSessionSource,
    ) {
        source.web_states[0].later_until = None;
        source.folded_todo_summaries.insert(
            "child-session".to_string(),
            FoldedTodoSummary {
                count: 2,
                first_title: Some("Check the alert sound".to_string()),
            },
        );

        let (status, tree) = session_tree_response(source, "child-session").await;

        let mut expected = expected_child_tree(serde_json::json!({ "mode": "repo_disabled" }));
        expected["sessions"][0]["category"] = serde_json::json!("done");
        expected["sessions"][0]["kind"] = serde_json::json!("Todo");
        expected["sessions"][0]["preview"] = serde_json::json!("Check the alert sound");

        assert_eq!((status, tree), (StatusCode::OK, expected));
    }

    #[rstest]
    #[case::enabled(true, false, false, serde_json::json!({ "mode": "enabled" }))]
    #[case::enabled_under_an_enabled_parent(
        true,
        true,
        true,
        serde_json::json!({ "mode": "enabled", "parentTitle": "Parent title" })
    )]
    #[case::inherited(
        false,
        true,
        true,
        serde_json::json!({ "mode": "inherited", "parentTitle": "Parent title" })
    )]
    #[tokio::test]
    async fn session_tree_route_reports_vibe_state(
        mut source: TestSessionSource,
        #[case] vibe_enabled: bool,
        #[case] launched_with_vibe: bool,
        #[case] parent_vibe_enabled: bool,
        #[case] expected_vibe_mode: serde_json::Value,
    ) {
        source.vibe_config = Arc::new(
            serde_yaml::from_str(indoc::indoc! {"
                orgs:
                  example-org:
                    vibe: true
            "})
            .unwrap(),
        );
        source.sessions[0].vibe_enabled = vibe_enabled;
        source.sessions[0].launched_with_vibe = launched_with_vibe;
        source.all_sessions[0] = source.sessions[0].clone();
        source.all_sessions[1].vibe_enabled = parent_vibe_enabled;
        source.all_sessions[1].label = Some("Parent title".to_string());

        let (status, tree) = session_tree_response(source, "child-session").await;

        assert_eq!(
            (status, tree),
            (StatusCode::OK, expected_child_tree(expected_vibe_mode)),
        );
    }

    #[tokio::test]
    async fn session_tree_route_marks_stopped_sessions_with_pending_background_tasks_waiting() {
        let mut source = source();
        source.all_sessions.truncate(1);
        source.all_sessions[0]
            .pending_bg_task_ids
            .insert("fixture-task-id".to_string());
        source.sessions[0]
            .pending_bg_task_ids
            .insert("fixture-task-id".to_string());
        source.web_states[0].later_until = None;

        assert_eq!(
            session_tree_response(source, "child-session").await,
            (
                StatusCode::OK,
                serde_json::json!({
                    "revision": 7,
                    "sessions": [{
                        "id": "child-session",
                        "parentId": null,
                        "engine": "claude",
                        "workType": null,
                        "workTypeNavLabel": null,
                        "workTypeDisplay": null,
                        "category": "waiting",
                        "isActive": true,
                        "kind": null,
                        "title": "child title",
                        "preview": "last message",
                        "readAt": null,
                        "elapsedSeconds": 100,
                        "task": {
                            "id": "task-id",
                            "number": 17,
                            "title": "task title",
                            "priority": 1,
                            "priorityOrder": 0,
                            "isClosed": false,
                        },
                        "repo": "example-org/example-repo",
                        "vibeMode": { "mode": "repo_disabled" },
                        "pullRequest": { "number": 42, "state": "Open" },
                        "pullRequests": [
                            { "number": 42, "state": "Open" },
                            { "number": 43, "state": "Open" },
                        ],
                    }],
                }),
            ),
        );
    }

    #[tokio::test]
    async fn session_tree_route_reparents_active_descendants_across_ended_sessions() {
        let mut source = source();
        source.all_sessions[0].engine = Engine::Codex;
        source.all_sessions[0].work_type = Some("development".to_string());
        let mut grandchild = session(SessionStatus::Stopped);
        grandchild.session_id = "grandchild-session".to_string();
        grandchild.ancestor_session_ids =
            vec!["parent-session".to_string(), "child-session".to_string()];
        grandchild.updated_at = Utc.timestamp_opt(800, 0).unwrap();
        grandchild.last_message = Some("working on delegated task".to_string());
        let mut sibling = session(SessionStatus::Ended);
        sibling.session_id = "sibling-session".to_string();
        sibling.ancestor_session_ids = vec!["parent-session".to_string()];
        sibling.updated_at = Utc.timestamp_opt(700, 0).unwrap();
        source.all_sessions.extend([grandchild, sibling]);
        source.title_by_id.extend([
            (
                "grandchild-session".to_string(),
                "Grandchild session".to_string(),
            ),
            ("sibling-session".to_string(), "Sibling session".to_string()),
        ]);
        source.repo_by_id.extend([
            (
                "grandchild-session".to_string(),
                "example-org/grandchild-repo".to_string(),
            ),
            (
                "sibling-session".to_string(),
                "example-org/sibling-repo".to_string(),
            ),
        ]);

        let (status, tree) = session_tree_response(source, "child-session").await;

        assert_eq!(
            (status, tree),
            (
                StatusCode::OK,
                serde_json::json!({
                "revision": 7,
                "sessions": [
                    {
                        "id": "child-session",
                        "parentId": null,
                        "engine": "codex",
                        "workType": "development",
                        "workTypeNavLabel": null,
                        "workTypeDisplay": null,
                        "category": "later",
                        "isActive": true,
                        "kind": "Stopped",
                        "title": "child title",
                        "preview": "last message",
                        "readAt": null,
                        "elapsedSeconds": 100,
                        "task": {
                            "id": "task-id",
                            "number": 17,
                            "title": "task title",
                            "priority": 1,
                            "priorityOrder": 0,
                            "isClosed": false,
                        },
                        "repo": "example-org/example-repo",
                        "vibeMode": { "mode": "repo_disabled" },
                        "pullRequest": { "number": 42, "state": "Open" },
                        "pullRequests": [
                            { "number": 42, "state": "Open" },
                            { "number": 43, "state": "Open" },
                        ],
                    },
                    {
                        "id": "grandchild-session",
                        "parentId": "child-session",
                        "engine": "claude",
                        "workType": null,
                        "workTypeNavLabel": null,
                        "workTypeDisplay": null,
                        "category": "needs_action",
                        "isActive": true,
                        "kind": "Stopped",
                        "title": "Grandchild session",
                        "preview": "working on delegated task",
                        "readAt": null,
                        "elapsedSeconds": 300,
                        "task": null,
                        "repo": "example-org/grandchild-repo",
                        "vibeMode": { "mode": "repo_disabled" },
                        "pullRequest": null,
                        "pullRequests": [],
                    },
                ],
                }),
            ),
        );
    }

    #[test]
    fn session_snapshot_title_reflects_manual_label_changes() {
        let cache = title_cache();
        let mut session = session(SessionStatus::Running);
        session.label = Some("initial title".to_string());
        let initial_title = session_display_name(cache, &session);
        session.label = Some("updated title".to_string());
        let updated_title = session_display_name(cache, &session);

        assert_eq!(
            (initial_title, updated_title),
            ("initial title".to_string(), "updated title".to_string()),
        );
    }

    #[test]
    fn repo_lookup_deduplicates_worktrees_and_reuses_the_cache_across_snapshots() {
        let mut active = session(SessionStatus::Running);
        active.session_id = "active-session".to_string();
        active.ancestor_session_ids = vec!["parent-session".to_string()];

        let mut parent = session(SessionStatus::Ended);
        parent.session_id = "parent-session".to_string();
        parent.cwd = active.cwd.clone();

        let mut unrelated = session(SessionStatus::Ended);
        unrelated.session_id = "unrelated-session".to_string();
        unrelated.cwd = PathBuf::from("/workspace/unrelated");

        let all_sessions = vec![active.clone(), parent, unrelated];
        let mut resolved_cwds = Vec::new();
        let repo_cache = RepoNameCache::default();
        let repos =
            resolve_repos_for_sessions(&[active.clone()], &all_sessions, &repo_cache, |cwd| {
                resolved_cwds.push(cwd.to_path_buf());
                "example-org/sample-repo".to_string()
            });
        let cached_repos =
            resolve_repos_for_sessions(&[active.clone()], &all_sessions, &repo_cache, |cwd| {
                resolved_cwds.push(cwd.to_path_buf());
                "example-org/second-repo".to_string()
            });

        assert_eq!(
            (repos, cached_repos, resolved_cwds),
            (
                HashMap::from([
                    (
                        "active-session".to_string(),
                        "example-org/sample-repo".to_string(),
                    ),
                    (
                        "parent-session".to_string(),
                        "example-org/sample-repo".to_string(),
                    ),
                ]),
                HashMap::from([
                    (
                        "active-session".to_string(),
                        "example-org/sample-repo".to_string(),
                    ),
                    (
                        "parent-session".to_string(),
                        "example-org/sample-repo".to_string(),
                    ),
                ]),
                vec![active.cwd],
            ),
        );
    }

    struct ExpectedSessionDetails<'a> {
        kind: Option<&'a str>,
        category_when_not_later: &'a str,
        is_paused: bool,
        unread: bool,
        crit_url: Option<&'a str>,
    }

    struct AgentStatusInboxCase<'a> {
        session_status: SessionStatus,
        state: Option<AgentStatusState>,
        status_kind: Option<&'a str>,
        category: &'a str,
        activity_status: &'a str,
        waiting_reason: Option<&'a str>,
        kind: Option<&'a str>,
        is_paused: bool,
        is_closed: bool,
        is_sweep_signaled: bool,
    }

    struct ExpectedSessionResponse<'a> {
        engine: &'a str,
        work_type: Option<&'a str>,
        work_type_nav_labels: serde_json::Value,
        updated_at: &'a str,
        elapsed_seconds: u64,
        can_open_in_terminal: bool,
    }

    fn expected_response(
        category: &str,
        later_until: Option<&str>,
        is_today: bool,
        details: ExpectedSessionDetails<'_>,
        response: ExpectedSessionResponse<'_>,
    ) -> serde_json::Value {
        let current_pull_request = serde_json::json!({
            "number": 42,
            "owner": "example-org",
            "repo": "example-repo",
            "title": "example pull request",
            "url": "https://example.com/pull/42",
            "headSha": "fixture-head",
            "mergeable": "CONFLICTING",
            "state": "Open",
            "ciState": "Failed",
            "isCurrentBranch": true,
        });
        let submitted_pull_request = serde_json::json!({
            "number": 43,
            "owner": "example-org",
            "repo": "example-repo",
            "title": "submitted pull request",
            "url": "https://example.com/pull/43",
            "headSha": "submitted-head",
            "state": "Open",
            "ciState": "Successful",
            "isCurrentBranch": false,
        });
        let mut expected = serde_json::json!({
            "revision": 7,
            "sessions": [{
                "id": "child-session",
                "engine": response.engine,
                "workType": response.work_type,
                "workTypeNavLabel": response
                    .work_type
                    .and_then(|work_type| response.work_type_nav_labels.get(work_type))
                    .cloned()
                    .unwrap_or(serde_json::Value::Null),
                "workTypeDisplay": response
                    .work_type
                    .and_then(|work_type| response.work_type_nav_labels.get(work_type))
                    .map(|_| serde_json::json!({ "icon": "code", "color": null })),
                "category": category,
                "isPaused": details.is_paused,
                "activityStatus": if category == "in_progress" { "working" } else { "stopped" },
                "waitingReason": null,
                "waitingForBackgroundTasks": false,
                "categoryWhenNotLater": details.category_when_not_later,
                "kind": details.kind,
                "title": "child title",
                "preview": "last message",
                "lastReplyLine": "last message",
                "readAt": null,
                "updatedAt": response.updated_at,
                "elapsedSeconds": response.elapsed_seconds,
                "unread": details.unread,
                "task": {
                    "id": "task-id",
                    "number": 17,
                    "title": "task title",
                    "priority": 1,
                    "priorityOrder": 0,
                    "isClosed": false
                },
                "tasks": [{
                    "id": "task-id",
                    "number": 17,
                    "title": "task title",
                    "priority": 1,
                    "priorityOrder": 0,
                    "isClosed": false
                }],
                "repo": "example-org/example-repo",
                "branch": "feature-example",
                "worktreePath": null,
                "canOpenInTerminal": response.can_open_in_terminal,
                "project": "parent project",
                "parent": {
                    "id": "parent-session",
                    "title": "parent title"
                },
                "hasSessionTree": false,
                "ancestorSessionIds": ["parent-session"],
                "launchId": null,
                "pullRequest": current_pull_request.clone(),
                "pullRequests": [current_pull_request, submitted_pull_request],
                "laterUntil": later_until,
                "untilDone": { "waiting": false, "targets": [] },
                "isToday": is_today,
                "critUrl": details.crit_url,
                "isWaitingForCritReview": false
            }]
        });
        expected["sessions"][0]["vibeMode"] = serde_json::json!({ "mode": "repo_disabled" });
        // A session that needs action for no listed reason waits as stopped.
        if details.kind == Some("Stopped") && details.category_when_not_later == "needs_action" {
            expected["sessions"][0]["waitingItems"] = waiting_since_last_activity("Stopped");
        }
        expected
    }

    fn one_background_task() -> serde_json::Value {
        serde_json::json!({ "backgroundTasks": 1, "subagents": 0 })
    }

    /// `waitingItems` holding one untitled item that started with the fixture's last conversation.
    fn waiting_since_last_activity(kind: &str) -> serde_json::Value {
        serde_json::json!([{ "kind": kind, "since": "1970-01-01T00:16:40Z" }])
    }

    fn stored_waiting_item(kind: &str, title: &str) -> serde_json::Value {
        serde_json::json!({
            "kind": kind,
            "since": "1970-01-01T00:16:40Z",
            "title": title,
            "seq": 1,
        })
    }

    fn question_inbox_response(kind: &str, preview: Option<&str>) -> serde_json::Value {
        let mut expected = expected_response(
            "needs_action",
            None,
            true,
            ExpectedSessionDetails {
                kind: Some(kind),
                category_when_not_later: "needs_action",
                is_paused: false,
                unread: true,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        if let Some(preview) = preview {
            expected["sessions"][0]["preview"] = serde_json::json!(preview);
        }
        expected
    }

    fn unanswered_question_transcript() -> Vec<serde_json::Value> {
        vec![
            serde_json::json!({
                "type": "assistant",
                "message": {"content": [{
                    "type": "tool_use",
                    "id": "fixture-earlier-question",
                    "name": "AskUserQuestion",
                    "input": {"questions": [{"question": "Which earlier option?"}]},
                }]},
            }),
            serde_json::json!({
                "type": "assistant",
                "message": {"content": [{
                    "type": "tool_use",
                    "id": "fixture-latest-question",
                    "name": "AskUserQuestion",
                    "input": {"questions": [{"question": "Which recent option?"}]},
                }]},
            }),
        ]
    }

    fn answered_question_transcript() -> Vec<serde_json::Value> {
        let mut records = unanswered_question_transcript();
        records.push(serde_json::json!({
            "type": "user",
            "message": {"content": [{
                "type": "tool_result",
                "tool_use_id": "fixture-latest-question",
                "content": "Your questions have been answered: \"Which recent option?\"=\"First fictional option\".",
            }]},
        }));
        records
    }

    #[rstest]
    #[case::one_question(
        serde_json::json!([{"question": "Which display mode?"}]),
        "Which display mode?",
        None,
        None,
    )]
    #[case::three_questions(
        serde_json::json!([
            {"question": "Which output format?"},
            {"question": "Include examples?"},
            {"question": "Include a summary?"},
        ]),
        "Which output format? +2",
        None,
        None,
    )]
    #[case::question_precedes_proposal_title(
        serde_json::json!([{"question": "Which display mode?"}]),
        "Which display mode?",
        Some("Synthetic proposal title"),
        None,
    )]
    #[case::question_precedes_todo_title(
        serde_json::json!([{"question": "Which display mode?"}]),
        "Which display mode?",
        None,
        Some("Synthetic todo title"),
    )]
    #[tokio::test]
    async fn ask_user_question_preview_shows_the_first_question_and_remaining_count(
        mut source: TestSessionSource,
        #[case] questions: serde_json::Value,
        #[case] expected_preview: &str,
        #[case] proposal_title: Option<&str>,
        #[case] todo_title: Option<&str>,
    ) {
        source.web_states[0].later_until = None;
        source.sessions[0].current_tool = Some("AskUserQuestion".to_string());
        source.sessions[0].current_tool_name = Some("AskUserQuestion".to_string());
        if let Some(title) = proposal_title {
            source
                .unanswered_proposal_titles
                .insert("child-session".to_string(), title.to_string());
        }
        if let Some(title) = todo_title {
            source
                .unanswered_todo_titles
                .insert("child-session".to_string(), title.to_string());
        }
        let transcript = serde_json::json!({
            "type": "assistant",
            "message": {"content": [{
                "type": "tool_use",
                "id": "fixture-question-request",
                "name": "AskUserQuestion",
                "input": {"questions": questions},
            }]},
        });
        let (_transcript_dir, transcript_path) = write_transcript(&[transcript]);
        source.sessions[0].transcript_path = Some(transcript_path);

        let mut expected = question_inbox_response("Question", Some(expected_preview));
        let question = serde_json::json!({
            "kind": "Question",
            "since": "1970-01-01T00:16:40Z",
            "title": expected_preview,
        });
        expected["sessions"][0]["waitingItems"] = proposal_title
            .map(|title| stored_waiting_item("Proposal", title))
            .into_iter()
            .chain(todo_title.map(|title| stored_waiting_item("Todo", title)))
            .chain([question])
            .collect();

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn question_preview_cache_refreshes_after_transcript_update(
        mut source: TestSessionSource,
    ) {
        source.web_states[0].later_until = None;
        source.sessions[0].current_tool = Some("AskUserQuestion".to_string());
        source.sessions[0].current_tool_name = Some("AskUserQuestion".to_string());
        let first_record = serde_json::json!({
            "type": "assistant",
            "message": {"content": [{
                "type": "tool_use",
                "id": "fixture-first-question",
                "name": "AskUserQuestion",
                "input": {"questions": [{"question": "Which initial layout?"}]},
            }]},
        });
        let (_transcript_dir, transcript_path) = write_transcript(&[first_record]);
        source.sessions[0].transcript_path = Some(transcript_path.clone());

        let router = Router::new().nest("/api", router_with_source(source));
        let (first_status, first_response) = sessions_request(&router, "/api/sessions").await;
        let mut transcript = std::fs::read(&transcript_path).unwrap();
        transcript.extend(
            serde_json::to_vec(&serde_json::json!({
                "type": "assistant",
                "message": {"content": [{
                    "type": "tool_use",
                    "id": "fixture-updated-question",
                    "name": "AskUserQuestion",
                    "input": {"questions": [{"question": "Which updated layout?"}]},
                }]},
            }))
            .unwrap(),
        );
        transcript.push(b'\n');
        std::fs::write(&transcript_path, transcript).unwrap();
        let token = first_response["token"].as_str().unwrap();
        let (second_status, _, updated_session_ids, second_response) =
            session_delta(&router, token).await;
        let mut expected_session = first_response["sessions"][0].clone();
        expected_session["preview"] = serde_json::json!("Which updated layout?");
        expected_session["waitingItems"][0]["title"] = serde_json::json!("Which updated layout?");

        assert_eq!(
            (
                first_status,
                first_response["sessions"][0]["preview"].clone(),
                second_status,
                updated_session_ids,
                second_response,
            ),
            (
                StatusCode::OK,
                serde_json::json!("Which initial layout?"),
                StatusCode::OK,
                vec!["child-session".to_string()],
                serde_json::json!({
                    "mode": "delta",
                    "revision": 7,
                    "updatedSessions": [expected_session],
                    "removedSessionIds": [],
                    "sessionOrder": ["child-session"],
                }),
            ),
        );
    }

    #[rstest]
    #[case::latest_question_is_answered(
        Some("AskUserQuestion"),
        answered_question_transcript(),
        "Question"
    )]
    #[case::current_tool_is_not_ask_user_question(
        None,
        unanswered_question_transcript(),
        "Stopped"
    )]
    #[tokio::test]
    async fn question_preview_falls_back_to_last_message_when_no_question_is_pending(
        mut source: TestSessionSource,
        #[case] current_tool: Option<&str>,
        #[case] records: Vec<serde_json::Value>,
        #[case] expected_kind: &str,
    ) {
        source.web_states[0].later_until = None;
        source.sessions[0].current_tool = current_tool.map(String::from);
        source.sessions[0].current_tool_name = current_tool.map(String::from);
        let (_transcript_dir, transcript_path) = write_transcript(&records);
        source.sessions[0].transcript_path = Some(transcript_path);

        let mut expected = question_inbox_response(expected_kind, None);
        expected["sessions"][0]["waitingItems"] = waiting_since_last_activity(expected_kind);

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn sessions_response_exposes_the_first_nonempty_reply_line(
        mut source: TestSessionSource,
    ) {
        source.web_states[0].later_until = None;
        let reply = indoc::indoc! {"

            First reply line
            Second reply line
        "};
        source.sessions[0].last_message = Some(reply.to_string());
        let mut expected = question_inbox_response("Stopped", None);
        expected["sessions"][0]["waitingItems"] = waiting_since_last_activity("Stopped");
        expected["sessions"][0]["preview"] = serde_json::json!(reply);
        expected["sessions"][0]["lastReplyLine"] = serde_json::json!("First reply line");

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn ask_user_question_preview_uses_pending_permission_data_without_transcript_question(
        mut source: TestSessionSource,
    ) {
        source.web_states[0].later_until = None;
        source.sessions[0].current_tool = Some("AskUserQuestion".to_string());
        source.sessions[0].current_tool_name = Some("AskUserQuestion".to_string());
        source.sessions[0]
            .pending_permission_agent_ids
            .insert(MAIN_THREAD_AGENT_KEY.to_string());
        source.sessions[0].pending_permission_request_ids.insert(
            MAIN_THREAD_AGENT_KEY.to_string(),
            "fixture-permission-question".to_string(),
        );
        source.message_loaders = super::super::messages::RouteLoaders::new(
            |_| Ok(Vec::new()),
            |_| Ok(Vec::new()),
            |_, _| Ok(()),
            |_| Ok(Vec::new()),
        )
        .with_permission_request_data_loader(|_, request_id| {
            Ok((request_id == "fixture-permission-question").then(|| {
                store::PermissionRequestData {
                    tool_name: Some("AskUserQuestion".to_string()),
                    tool_input: serde_json::json!({
                        "questions": [{"question": "Which fallback should appear?"}],
                    }),
                    pending: true,
                    requested_at: None,
                }
            }))
        });

        let mut expected =
            question_inbox_response("Approve", Some("Which fallback should appear?"));
        expected["sessions"][0]["waitingItems"] = serde_json::json!([{
            "kind": "Question",
            "since": "1970-01-01T00:16:40Z",
            "title": "Which fallback should appear?",
            "requestId": "fixture-permission-question",
        }]);

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn inbox_response_survives_question_preview_lookup_failure(
        mut source: TestSessionSource,
    ) {
        source.web_states[0].later_until = None;
        source.sessions[0].current_tool = Some("AskUserQuestion".to_string());
        source.sessions[0].current_tool_name = Some("AskUserQuestion".to_string());
        source.question_preview_error = true;

        let mut expected = question_inbox_response("Question", None);
        expected["sessions"][0]["waitingItems"] = waiting_since_last_activity("Question");

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn sessions_route_preserves_crit_exposed_url_from_alias_registration(
        mut source: TestSessionSource,
    ) {
        source.web_states[0].later_until = None;
        source.web_states[0].is_today = false;
        source.sessions[0].status = SessionStatus::WaitingInput;
        source.sessions[0].created_at =
            Utc.timestamp_opt(700, 0).single().expect("valid timestamp");
        source.sessions[0].last_prompted_at =
            Some(Utc.timestamp_opt(900, 0).single().expect("valid timestamp"));
        source.sessions[0].crit_urls = vec!["http://127.0.0.1:6000".to_string()];
        source.unanswered_todo_titles.insert(
            "child-session".to_string(),
            "Check the sample page".to_string(),
        );
        source.sessions[0].web_uis = vec![
            WebUiRegistration {
                name: "Editor".to_owned(),
                url: "http://127.0.0.1:6001/design/sample/".to_owned(),
                exposed_url: Some("https://public.example.test/design/sample/".to_owned()),
            },
            WebUiRegistration {
                name: "Review panel".to_owned(),
                url: "http://127.0.0.1:6000".to_owned(),
                exposed_url: Some("https://review.example.test/crit".to_owned()),
            },
        ];
        let review_document_dir = tempfile::TempDir::new().unwrap();
        let review_document_path = review_document_dir.path().join("fixture-draft.md");
        let queued_review_document_path = review_document_dir.path().join("queued-draft.md");
        std::fs::write(&review_document_path, "fixture").unwrap();
        std::fs::write(&queued_review_document_path, "queued fixture").unwrap();
        let _review_lock =
            crate::shared::human_in_the_loop::LockGuard::acquire(&review_document_path).unwrap();
        let _queued_review_lock =
            crate::shared::human_in_the_loop::LockGuard::acquire(&queued_review_document_path)
                .unwrap();
        source.sessions[0].pending_human_review_ids.insert(format!(
            "fixture-review\0v2\0{}\0{}\0",
            42,
            review_document_path.display()
        ));
        source.sessions[0].pending_human_review_ids.insert(format!(
            "queued-review\0v2\0{}\0{}\0",
            43,
            queued_review_document_path.display()
        ));
        source.sessions[0].work_type = Some("release-guide".to_string());
        source.all_sessions[0].work_type = Some("release-guide".to_string());
        source.work_types.insert(
            "release-guide".to_string(),
            AgentWorkTypeConfig {
                icon: "code".to_string(),
                color: AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Cyan),
                nav_label: Some("Guides".to_string()),
                persistent: false,
            },
        );
        let mut expected = expected_response(
            "needs_action",
            None,
            false,
            ExpectedSessionDetails {
                kind: Some("Todo"),
                category_when_not_later: "needs_action",
                is_paused: false,
                unread: false,
                crit_url: Some("http://127.0.0.1:6000"),
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: Some("release-guide"),
                work_type_nav_labels: serde_json::json!({"release-guide": "Guides"}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 200,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["webUis"] = serde_json::json!([
            {
                "name": "Editor",
                "url": "http://127.0.0.1:6001/design/sample/",
                "exposedUrl": "https://public.example.test/design/sample/"
            },
            {
                "name": "crit",
                "url": "http://127.0.0.1:6000",
                "exposedUrl": "https://review.example.test/crit"
            }
        ]);
        expected["sessions"][0]["reviewDocumentIds"] =
            serde_json::json!(["fixture-review", "queued-review"]);
        expected["sessions"][0]["isWaitingForCritReview"] = serde_json::json!(true);
        expected["sessions"][0]["preview"] = serde_json::json!("Check the sample page");
        expected["sessions"][0]["waitingItems"] = serde_json::json!([
            {
                "kind": "Review",
                "since": "1970-01-01T00:00:00.000000042Z",
                "document": {
                    "id": "fixture-review",
                    "kind": "draft",
                    "target": { "path": "fixture-draft.md" },
                },
            },
            {
                "kind": "Review",
                "since": "1970-01-01T00:00:00.000000043Z",
                "document": {
                    "id": "queued-review",
                    "kind": "draft",
                    "target": { "path": "queued-draft.md" },
                },
            },
            { "kind": "Review", "since": "1970-01-01T00:15:00Z" },
            stored_waiting_item("Todo", "Check the sample page"),
        ]);

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[case::still_waiting(false)]
    #[case::finished(true)]
    #[tokio::test]
    async fn sessions_feed_reports_crit_review_of_a_working_session_while_todo_remains(
        mut source: TestSessionSource,
        #[case] review_finished: bool,
    ) {
        source.sessions[0].status = SessionStatus::Running;
        source.sessions[0].crit_urls = vec!["http://127.0.0.1:6000".to_string()];
        if review_finished {
            source.sessions[0]
                .crit_not_waiting_urls
                .insert("http://127.0.0.1:6000".to_string());
        }
        source.unanswered_todo_titles.insert(
            "child-session".to_string(),
            "Check the sample page".to_string(),
        );

        let mut expected = expected_response(
            "later",
            Some("1970-01-01T01:18:20Z"),
            true,
            ExpectedSessionDetails {
                kind: Some("Todo"),
                category_when_not_later: "needs_action",
                is_paused: false,
                unread: false,
                crit_url: Some("http://127.0.0.1:6000"),
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["activityStatus"] = serde_json::json!("working");
        expected["sessions"][0]["preview"] = serde_json::json!("Check the sample page");
        expected["sessions"][0]["webUis"] = serde_json::json!([{
            "name": "crit",
            "url": "http://127.0.0.1:6000",
        }]);
        expected["sessions"][0]["waitingItems"] =
            serde_json::json!([stored_waiting_item("Todo", "Check the sample page"),]);
        if !review_finished {
            expected["sessions"][0]["unlistedWaitingItems"] = waiting_since_last_activity("Review");
        }

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[case::daemon_running(true)]
    #[case::daemon_stopped(false)]
    #[tokio::test]
    async fn sessions_route_exposes_crit_web_ui_only_while_crit_url_is_registered(
        mut source: TestSessionSource,
        #[case] crit_daemon_running: bool,
    ) {
        const CRIT_URL: &str = "http://127.0.0.1:6000";

        source.web_states[0].later_until = None;
        source.web_states[0].is_today = false;
        source.sessions[0].status = SessionStatus::Running;
        source.sessions[0].crit_urls = if crit_daemon_running {
            vec![CRIT_URL.to_string()]
        } else {
            Vec::new()
        };
        source.sessions[0].web_uis = vec![WebUiRegistration {
            name: "crit".to_owned(),
            url: CRIT_URL.to_owned(),
            exposed_url: Some("https://review.example.test/crit".to_owned()),
        }];

        let mut expected = expected_response(
            "in_progress",
            None,
            false,
            ExpectedSessionDetails {
                kind: None,
                category_when_not_later: "in_progress",
                is_paused: false,
                unread: false,
                crit_url: crit_daemon_running.then_some(CRIT_URL),
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        if crit_daemon_running {
            expected["sessions"][0]["webUis"] = serde_json::json!([
                {
                    "name": "crit",
                    "url": CRIT_URL,
                    "exposedUrl": "https://review.example.test/crit"
                }
            ]);
            expected["sessions"][0]["unlistedWaitingItems"] = waiting_since_last_activity("Review");
        }

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn sessions_route_returns_deltas_for_known_tokens_and_full_data_for_unknown_tokens(
        mut source: TestSessionSource,
    ) {
        source.sessions[0].work_type = Some("fixture-work-type".to_string());
        source.all_sessions[0].work_type = Some("fixture-work-type".to_string());
        let mut removed_session = session(SessionStatus::Stopped);
        removed_session.session_id = "removed-session".to_string();
        source.sessions.push(removed_session.clone());
        source.all_sessions.push(removed_session);
        let router = Router::new().nest(
            "/api",
            router_with_source(UpdatingTestSessionSource {
                source,
                snapshot_count: Arc::new(AtomicUsize::new(0)),
                resolved_proposal_session_id: None,
            }),
        );

        let (full_status, full) = sessions_request(&router, "/api/sessions").await;
        let full_token = full["token"].as_str().unwrap();
        let (delta_status, delta) =
            sessions_request(&router, &format!("/api/sessions?since={full_token}")).await;
        let delta_token = delta["token"].as_str().unwrap();
        let (unchanged_status, unchanged) =
            sessions_request(&router, &format!("/api/sessions?since={delta_token}")).await;
        let (fallback_status, fallback) =
            sessions_request(&router, "/api/sessions?since=expired-token").await;
        let mut updated_child = full["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|session| session["id"] == "child-session")
            .unwrap()
            .clone();
        updated_child["elapsedSeconds"] = serde_json::json!(102);
        updated_child["workTypeNavLabel"] = serde_json::json!("Synthetic label");
        updated_child["workTypeDisplay"] = serde_json::json!({ "icon": "code", "color": null });
        let mut fallback_child = updated_child.clone();
        fallback_child["elapsedSeconds"] = serde_json::json!(104);
        let mut full_without_token = full.clone();
        full_without_token.as_object_mut().unwrap().remove("token");
        let mut delta_without_token = delta.clone();
        delta_without_token.as_object_mut().unwrap().remove("token");
        let mut unchanged_without_token = unchanged.clone();
        unchanged_without_token
            .as_object_mut()
            .unwrap()
            .remove("token");
        let mut fallback_without_token = fallback.clone();
        fallback_without_token
            .as_object_mut()
            .unwrap()
            .remove("token");

        assert_eq!(
            (
                full_status,
                full_without_token,
                delta_status,
                delta_without_token,
                unchanged_status,
                unchanged_without_token,
                fallback_status,
                fallback_without_token,
            ),
            (
                StatusCode::OK,
                serde_json::json!({
                    "mode": "full",
                    "revision": 7,
                    "sessions": full["sessions"],
                }),
                StatusCode::OK,
                serde_json::json!({
                    "mode": "delta",
                    "revision": 8,
                    "updatedSessions": [updated_child.clone()],
                    "removedSessionIds": ["removed-session"],
                    "sessionOrder": ["child-session"],
                }),
                StatusCode::OK,
                serde_json::json!({
                    "mode": "delta",
                    "revision": 8,
                    "updatedSessions": [],
                    "removedSessionIds": [],
                    "sessionOrder": ["child-session"],
                }),
                StatusCode::OK,
                serde_json::json!({
                    "mode": "full",
                    "revision": 8,
                    "sessions": [fallback_child],
                }),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn session_scoped_message_store_changes_update_only_the_affected_session(
        mut source: TestSessionSource,
    ) {
        let sessions_dir = tempfile::tempdir().unwrap();
        let mut sibling = source.sessions[0].clone();
        sibling.session_id = "sibling-session".to_string();
        source.sessions.push(sibling.clone());
        source.all_sessions.push(sibling);
        store::save_session_to(sessions_dir.path(), &source.sessions[0]).unwrap();
        store::save_session_to(sessions_dir.path(), &source.sessions[1]).unwrap();
        let initial_revision = store::session_store_revision_from(sessions_dir.path()).unwrap();
        source.session_store_dir = Some(sessions_dir.path().to_path_buf());

        let router = Router::new().nest("/api", router_with_source(source));
        let (full_status, full) = sessions_request(&router, "/api/sessions").await;
        let mut token = full["token"].as_str().unwrap().to_string();
        let mut deltas = Vec::new();

        macro_rules! record_delta {
            () => {{
                let (status, next_token, _, response) = session_delta(&router, &token).await;
                token = next_token;
                deltas.push((status, response));
            }};
        }

        let session_id = "child-session";
        let tool_input = serde_json::json!({"command": "fixture command"});
        let permission_denial_seq = store::add_permission_denied_from(
            sessions_dir.path(),
            session_id,
            Some("fixture-tool-use"),
            "Bash",
            &tool_input,
            Some("fixture reason"),
        )
        .unwrap();
        record_delta!();
        store::resolve_permission_denied_from(
            sessions_dir.path(),
            session_id,
            permission_denial_seq,
            store::PermissionDeniedResolution::Approved,
        )
        .unwrap();
        record_delta!();
        store::add_permission_denied_from(
            sessions_dir.path(),
            session_id,
            Some("fixture-unclassified-use"),
            "Bash",
            &tool_input,
            None,
        )
        .unwrap();
        record_delta!();
        store::resolve_matching_unclassified_permission_denials_from(
            sessions_dir.path(),
            session_id,
            "Bash",
            &tool_input,
            store::PermissionDeniedResolution::Dismissed,
        )
        .unwrap();
        record_delta!();

        let first_proposal_seq = store::add_agent_proposal_in(
            sessions_dir.path(),
            session_id,
            r#"{"title":"fixture first proposal"}"#,
        )
        .unwrap();
        record_delta!();
        let second_proposal_seq = store::add_agent_proposal_in(
            sessions_dir.path(),
            session_id,
            r#"{"title":"fixture second proposal"}"#,
        )
        .unwrap();
        record_delta!();
        store::edit_agent_proposal_from(
            sessions_dir.path(),
            session_id,
            second_proposal_seq,
            r#"{"title":"fixture edited proposal"}"#,
        )
        .unwrap();
        record_delta!();
        store::write_agent_proposal_answer_at_from(
            sessions_dir.path(),
            session_id,
            second_proposal_seq,
            "fixture answer",
            Utc.timestamp_opt(1_100, 0).unwrap(),
        )
        .unwrap();
        record_delta!();
        store::resolve_agent_proposal_from(
            sessions_dir.path(),
            session_id,
            first_proposal_seq,
            Some("fixture comment"),
        )
        .unwrap();
        record_delta!();

        let todo_seq = store::add_agent_todo_in(
            sessions_dir.path(),
            session_id,
            "fixture todo",
            Some("fixture details"),
            false,
        )
        .unwrap();
        record_delta!();
        store::edit_agent_todo_from(
            sessions_dir.path(),
            session_id,
            todo_seq,
            "fixture edited todo",
            Some("fixture edited details"),
            false,
        )
        .unwrap();
        record_delta!();
        store::edit_agent_todo_from(
            sessions_dir.path(),
            session_id,
            todo_seq,
            "fixture edited todo",
            Some("fixture edited details"),
            true,
        )
        .unwrap();
        record_delta!();
        store::resolve_agent_todo_from(
            sessions_dir.path(),
            session_id,
            todo_seq,
            store::TodoResolution::Completed,
            Some("fixture completion"),
        )
        .unwrap();
        record_delta!();

        let (unchanged_status, _, _, unchanged_response) = session_delta(&router, &token).await;
        deltas.push((unchanged_status, unchanged_response));

        let updated_session = full["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|session| session["id"] == session_id)
            .unwrap()
            .clone();
        let session_order = full["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|session| session["id"].clone())
            .collect::<Vec<_>>();
        let changed_delta = serde_json::json!({
            "mode": "delta",
            "revision": 0,
            "updatedSessions": [updated_session],
            "removedSessionIds": [],
            "sessionOrder": session_order.clone(),
        });
        let unchanged_delta = serde_json::json!({
            "mode": "delta",
            "revision": initial_revision + 13,
            "updatedSessions": [],
            "removedSessionIds": [],
            "sessionOrder": session_order,
        });
        let expected_deltas = (1..=13)
            .zip([
                None,
                None,
                None,
                None,
                Some("826ccc5fc8f2f807b4a3f054c9b44d80d7d6dd934516c77f80140f4a9597d6e8"),
                Some("94272bd77da0076ea9569bc71ec32c88726b78d00eaf938148d74040cf12feb7"),
                Some("24837dff397c9fa77573075d1ddca4a3ec87bb4cf444485a7993be98164064fe"),
                Some("826ccc5fc8f2f807b4a3f054c9b44d80d7d6dd934516c77f80140f4a9597d6e8"),
                None,
                Some("5370e174336ce09c26f7e7bf4ad94a215c137720e768ee2e25b38c4608ee65e4"),
                Some("c7a3b6c978e669e5a35acab8546aec055cd350918bb2d6483f681957393d804b"),
                Some("f3adb597a32eaabe60e9eaca0d7044c94ed27d0a6f291104a4a13491c32af3ec"),
                None,
            ])
            .map(|(offset, pending_card_revision)| {
                let mut delta = changed_delta.clone();
                delta["revision"] = serde_json::json!(initial_revision + offset);
                if let Some(pending_card_revision) = pending_card_revision {
                    delta["updatedSessions"][0]["pendingCardRevision"] =
                        serde_json::json!(pending_card_revision);
                }
                (StatusCode::OK, delta)
            })
            .chain(std::iter::once((StatusCode::OK, unchanged_delta)))
            .collect::<Vec<_>>();

        assert_eq!((full_status, deltas), (StatusCode::OK, expected_deltas),);
    }

    #[rstest]
    #[tokio::test]
    async fn sessions_route_marks_tree_available_for_live_relatives_across_ended_ancestors(
        mut source: TestSessionSource,
    ) {
        source.sessions[0].status = SessionStatus::Running;
        source.all_sessions[0] = source.sessions[0].clone();
        let mut ended_intermediate = session(SessionStatus::Ended);
        ended_intermediate.session_id = "ended-intermediate-session".to_string();
        ended_intermediate.ancestor_session_ids =
            vec!["parent-session".to_string(), "child-session".to_string()];
        let mut descendant = session(SessionStatus::Running);
        descendant.session_id = "live-descendant-session".to_string();
        descendant.ancestor_session_ids = vec![
            "parent-session".to_string(),
            "child-session".to_string(),
            "ended-intermediate-session".to_string(),
        ];
        source.all_sessions.extend([ended_intermediate, descendant]);
        source.web_states[0].later_until = None;

        let mut expected = expected_response(
            "in_progress",
            None,
            true,
            ExpectedSessionDetails {
                kind: None,
                category_when_not_later: "in_progress",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["hasSessionTree"] = serde_json::json!(true);

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[case::with_estimate(Some(100))]
    #[case::without_estimate(None)]
    #[tokio::test]
    async fn sessions_route_includes_compacting_state(
        mut source: TestSessionSource,
        #[case] estimate_seconds: Option<u64>,
    ) {
        source.sessions[0].status = SessionStatus::Running;
        source.web_states[0].later_until = None;
        source.web_states[0].compacting_started_at = Some(
            DateTime::parse_from_rfc3339("1970-01-01T00:16:20Z")
                .expect("fixture timestamp is valid")
                .with_timezone(&Utc),
        );
        source.web_states[0].compaction_estimate_seconds = estimate_seconds;

        let actual = sessions_response(source).await;
        let mut expected = expected_response(
            "in_progress",
            None,
            true,
            ExpectedSessionDetails {
                kind: None,
                category_when_not_later: "in_progress",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["compactingStartedAt"] = serde_json::json!("1970-01-01T00:16:20Z");
        if let Some(estimate_seconds) = estimate_seconds {
            expected["sessions"][0]["compactionEstimateSeconds"] =
                serde_json::json!(estimate_seconds);
        }

        assert_eq!(actual, (StatusCode::OK, expected));
    }

    #[rstest]
    #[case::turn_running(SessionStatus::Running, false)]
    #[case::only_background_task_left(SessionStatus::Stopped, true)]
    #[tokio::test]
    async fn unanswered_proposal_moves_a_working_session_to_needs_action(
        mut source: TestSessionSource,
        #[case] status: SessionStatus,
        #[case] has_background_task: bool,
    ) {
        source.sessions[0].status = status;
        if has_background_task {
            source.sessions[0]
                .pending_bg_task_ids
                .insert("fixture-task-id".to_string());
        }
        source.web_states[0].later_until = None;
        source
            .unanswered_proposal_titles
            .insert("child-session".to_string(), "Sample proposal".to_string());

        let mut expected = expected_response(
            "needs_action",
            None,
            true,
            ExpectedSessionDetails {
                kind: Some("Proposal"),
                category_when_not_later: "needs_action",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["preview"] = serde_json::json!("Sample proposal");
        expected["sessions"][0]["waitingItems"] =
            serde_json::json!([stored_waiting_item("Proposal", "Sample proposal")]);
        if has_background_task {
            expected["sessions"][0]["runningTaskCounts"] = one_background_task();
        } else {
            expected["sessions"][0]["activityStatus"] = serde_json::json!("working");
        }

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn incomplete_todo_moves_a_running_session_to_needs_action(
        mut source: TestSessionSource,
    ) {
        source.sessions[0].status = SessionStatus::Running;
        source.web_states[0].later_until = None;
        source
            .unanswered_todo_titles
            .insert("child-session".to_string(), "Check the page".to_string());

        let mut expected = expected_response(
            "needs_action",
            None,
            true,
            ExpectedSessionDetails {
                kind: Some("Todo"),
                category_when_not_later: "needs_action",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["activityStatus"] = serde_json::json!("working");
        expected["sessions"][0]["preview"] = serde_json::json!("Check the page");
        expected["sessions"][0]["waitingItems"] =
            serde_json::json!([stored_waiting_item("Todo", "Check the page")]);

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn folded_todos_keep_a_running_session_out_of_needs_action(
        mut source: TestSessionSource,
    ) {
        source.sessions[0].status = SessionStatus::Running;
        source.web_states[0].later_until = None;
        source.folded_todo_summaries.insert(
            "child-session".to_string(),
            FoldedTodoSummary {
                count: 2,
                first_title: Some("Check the alert sound".to_string()),
            },
        );

        let mut expected = expected_response(
            "in_progress",
            None,
            true,
            ExpectedSessionDetails {
                kind: Some("Todo"),
                category_when_not_later: "in_progress",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["todoLaterCount"] = serde_json::json!(2);
        expected["sessions"][0]["todoLaterTitle"] = serde_json::json!("Check the alert sound");
        expected["sessions"][0]["preview"] = serde_json::json!("Check the alert sound");

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn folded_todos_alone_do_not_keep_a_stopped_session_in_needs_action(
        mut source: TestSessionSource,
    ) {
        source.web_states[0].later_until = None;
        source.folded_todo_summaries.insert(
            "child-session".to_string(),
            FoldedTodoSummary {
                count: 2,
                first_title: Some("Check the alert sound".to_string()),
            },
        );

        let mut expected = expected_response(
            "done",
            None,
            true,
            ExpectedSessionDetails {
                kind: Some("Todo"),
                category_when_not_later: "done",
                is_paused: false,
                unread: true,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["todoLaterCount"] = serde_json::json!(2);
        expected["sessions"][0]["todoLaterTitle"] = serde_json::json!("Check the alert sound");
        expected["sessions"][0]["preview"] = serde_json::json!("Check the alert sound");

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn folded_todos_do_not_demote_exit_plan_mode_from_needs_action(
        mut source: TestSessionSource,
    ) {
        source.sessions[0].current_tool_name = Some("ExitPlanMode".to_string());
        source.web_states[0].later_until = None;
        source.folded_todo_summaries.insert(
            "child-session".to_string(),
            FoldedTodoSummary {
                count: 1,
                first_title: Some("Check the alert sound".to_string()),
            },
        );

        let mut expected = expected_response(
            "needs_action",
            None,
            true,
            ExpectedSessionDetails {
                kind: Some("Plan"),
                category_when_not_later: "needs_action",
                is_paused: false,
                unread: true,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["waitingItems"] = waiting_since_last_activity("Plan");
        expected["sessions"][0]["todoLaterCount"] = serde_json::json!(1);
        expected["sessions"][0]["todoLaterTitle"] = serde_json::json!("Check the alert sound");
        expected["sessions"][0]["preview"] = serde_json::json!("Check the alert sound");

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[case::failed(SessionStatus::Failed, None, "Error", false)]
    #[case::crit_review(
        SessionStatus::WaitingInput,
        Some("https://crit.example/review/1"),
        "Review",
        true
    )]
    #[tokio::test]
    async fn folded_todos_do_not_hide_error_or_review_kinds(
        mut source: TestSessionSource,
        #[case] status: SessionStatus,
        #[case] crit_url: Option<&str>,
        #[case] expected_kind: &str,
        #[case] is_waiting_for_crit_review: bool,
    ) {
        source.sessions[0].status = status;
        source.sessions[0].crit_urls = crit_url.map_or_else(Vec::new, |url| vec![url.to_string()]);
        source.web_states[0].later_until = None;
        source.folded_todo_summaries.insert(
            "child-session".to_string(),
            FoldedTodoSummary {
                count: 1,
                first_title: Some("Check the alert sound".to_string()),
            },
        );
        source.folded_todos = vec![store::IncompleteAgentTodo {
            session_id: "child-session".to_string(),
            seq: 1,
            title: "Check the alert sound".to_string(),
            detail: None,
            folded: true,
            added_folded: false,
            created_at: Utc.timestamp_opt(1_000, 0).unwrap(),
        }];

        let mut expected = expected_response(
            "needs_action",
            None,
            true,
            ExpectedSessionDetails {
                kind: Some(expected_kind),
                category_when_not_later: "needs_action",
                is_paused: false,
                unread: false,
                crit_url,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["todoLaterCount"] = serde_json::json!(1);
        expected["sessions"][0]["todoLaterTitle"] = serde_json::json!("Check the alert sound");
        expected["sessions"][0]["preview"] = serde_json::json!("Check the alert sound");
        expected["sessions"][0]["isWaitingForCritReview"] =
            serde_json::json!(is_waiting_for_crit_review);
        expected["sessions"][0]["waitingItems"] = waiting_since_last_activity(expected_kind);
        expected["sessions"][0]["unlistedWaitingItems"] =
            serde_json::json!([stored_waiting_item("Todo", "Check the alert sound")]);
        if status == SessionStatus::Failed {
            expected["sessions"][0]["waitingItems"][0]["title"] = serde_json::json!("last message");
        }
        if let Some(crit_url) = crit_url {
            expected["sessions"][0]["webUis"] = serde_json::json!([{
                "name": "crit",
                "url": crit_url,
            }]);
        }

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn ended_folded_todos_remain_in_the_session_feed(mut source: TestSessionSource) {
        source.sessions.clear();
        source.all_sessions[0].status = SessionStatus::Ended;
        source.all_sessions[0].archived_at = Some(Utc.timestamp_opt(1_100, 0).unwrap());
        source.folded_todo_summaries.insert(
            "child-session".to_string(),
            FoldedTodoSummary {
                count: 1,
                first_title: Some("Check the alert sound".to_string()),
            },
        );

        let mut expected = expected_response(
            "later",
            Some("1970-01-01T01:18:20Z"),
            true,
            ExpectedSessionDetails {
                kind: Some("Todo"),
                category_when_not_later: "done",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["todoLaterCount"] = serde_json::json!(1);
        expected["sessions"][0]["todoLaterTitle"] = serde_json::json!("Check the alert sound");
        expected["sessions"][0]["preview"] = serde_json::json!("Check the alert sound");
        expected["sessions"][0]["isEnded"] = serde_json::json!(true);
        expected["sessions"][0]["isArchived"] = serde_json::json!(true);

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn an_unfolded_todo_keeps_a_mixed_session_in_needs_action(mut source: TestSessionSource) {
        source.sessions[0].status = SessionStatus::Running;
        source.web_states[0].later_until = None;
        source.unanswered_todo_titles.insert(
            "child-session".to_string(),
            "Check the page now".to_string(),
        );
        source.folded_todo_summaries.insert(
            "child-session".to_string(),
            FoldedTodoSummary {
                count: 1,
                first_title: Some("Check the alert sound".to_string()),
            },
        );

        let mut expected = expected_response(
            "needs_action",
            None,
            true,
            ExpectedSessionDetails {
                kind: Some("Todo"),
                category_when_not_later: "needs_action",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["activityStatus"] = serde_json::json!("working");
        expected["sessions"][0]["preview"] = serde_json::json!("Check the page now");
        expected["sessions"][0]["todoLaterCount"] = serde_json::json!(1);
        expected["sessions"][0]["todoLaterTitle"] = serde_json::json!("Check the alert sound");
        expected["sessions"][0]["waitingItems"] =
            serde_json::json!([stored_waiting_item("Todo", "Check the page now")]);

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn incomplete_todo_keeps_ended_session_available_for_conversation(
        mut source: TestSessionSource,
    ) {
        source.sessions.clear();
        source.all_sessions.truncate(1);
        source.all_sessions[0].status = SessionStatus::Ended;
        source
            .unanswered_todo_titles
            .insert("child-session".to_string(), "Check the page".to_string());

        let mut expected = expected_response(
            "later",
            Some("1970-01-01T01:18:20Z"),
            true,
            ExpectedSessionDetails {
                kind: Some("Todo"),
                category_when_not_later: "needs_action",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["preview"] = serde_json::json!("Check the page");
        expected["sessions"][0]["isEnded"] = serde_json::json!(true);
        expected["sessions"][0]["waitingItems"] =
            serde_json::json!([stored_waiting_item("Todo", "Check the page")]);

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn ended_session_with_pending_proposal_updates_feed_after_resolution(
        mut source: TestSessionSource,
    ) {
        source.sessions.clear();
        source.all_sessions.truncate(1);
        source.all_sessions[0].status = SessionStatus::Ended;
        source
            .unanswered_proposal_titles
            .insert("child-session".to_string(), "Sample proposal".to_string());
        source.agent_response_timestamps.insert(
            "child-session".to_string(),
            Utc.timestamp_opt(1_050, 0).unwrap(),
        );
        source.pending_card_revisions.insert(
            "child-session".to_string(),
            "pending-proposal-signature".to_string(),
        );

        let router = Router::new().nest(
            "/api",
            router_with_source(UpdatingTestSessionSource {
                source,
                snapshot_count: Arc::new(AtomicUsize::new(0)),
                resolved_proposal_session_id: Some("child-session".to_string()),
            }),
        );
        let (full_status, full) = sessions_request(&router, "/api/sessions").await;
        let token = full["token"].as_str().unwrap().to_string();
        let (delta_status, _, _, delta) = session_delta(&router, &token).await;
        let mut full_without_token = full.clone();
        full_without_token.as_object_mut().unwrap().remove("token");

        let mut expected_full = expected_response(
            "later",
            Some("1970-01-01T01:18:20Z"),
            true,
            ExpectedSessionDetails {
                kind: Some("Proposal"),
                category_when_not_later: "needs_action",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 51,
                can_open_in_terminal: true,
            },
        );
        expected_full["mode"] = serde_json::json!("full");
        expected_full["sessions"][0]["waitingItems"] =
            serde_json::json!([stored_waiting_item("Proposal", "Sample proposal")]);
        expected_full["sessions"][0]["preview"] = serde_json::json!("Sample proposal");
        expected_full["sessions"][0]["isEnded"] = serde_json::json!(true);
        expected_full["sessions"][0]["pendingCardRevision"] =
            serde_json::json!("pending-proposal-signature");

        assert_eq!(
            (full_status, full_without_token, delta_status, delta),
            (
                StatusCode::OK,
                expected_full,
                StatusCode::OK,
                serde_json::json!({
                    "mode": "delta",
                    "revision": 8,
                    "updatedSessions": [],
                    "removedSessionIds": ["child-session"],
                    "sessionOrder": [],
                }),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn recently_ended_sessions_remain_in_the_session_feed(mut source: TestSessionSource) {
        source.sessions.clear();
        source.all_sessions.truncate(1);
        source.all_sessions[0].status = SessionStatus::Ended;
        source.all_sessions[0].last_prompted_at = Some(Utc.timestamp_opt(1_050, 0).unwrap());

        let mut expected = expected_response(
            "later",
            Some("1970-01-01T01:18:20Z"),
            true,
            ExpectedSessionDetails {
                kind: None,
                category_when_not_later: "done",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 50,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["isEnded"] = serde_json::json!(true);

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn explicit_close_keeps_an_ended_session_with_an_unanswered_todo_out_of_the_feed(
        mut source: TestSessionSource,
    ) {
        source.sessions.clear();
        source.all_sessions.truncate(1);
        source.all_sessions[0].status = SessionStatus::Ended;
        source
            .closed_session_ids
            .insert("child-session".to_string());
        source
            .unanswered_todo_titles
            .insert("child-session".to_string(), "Check the page".to_string());

        assert_eq!(
            sessions_response(source).await,
            (
                StatusCode::OK,
                serde_json::json!({
                    "revision": 7,
                    "sessions": [],
                }),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn stopped_later_session_with_pending_task_waits_when_not_later(
        mut source: TestSessionSource,
    ) {
        source.sessions[0]
            .pending_bg_task_ids
            .insert("fixture-task-id".to_string());

        let mut expected = expected_response(
            "later",
            Some("1970-01-01T01:18:20Z"),
            true,
            ExpectedSessionDetails {
                kind: None,
                category_when_not_later: "waiting",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["waitingForBackgroundTasks"] = serde_json::json!(true);
        expected["sessions"][0]["runningTaskCounts"] = one_background_task();

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[case::without_agent_status(None)]
    #[case::configured_done_with_pending_task(Some(AgentStatusState::Done))]
    #[case::waiting_with_background_task(Some(AgentStatusState::Waiting))]
    #[tokio::test]
    async fn stopped_claude_with_pending_task_uses_shared_background_status(
        mut source: TestSessionSource,
        #[case] status_state: Option<AgentStatusState>,
    ) {
        source.sessions[0]
            .pending_bg_task_ids
            .insert("fixture-task-id".to_string());
        source.web_states[0].later_until = None;
        if let Some(state) = status_state {
            let status_kind = "work_finished";
            source.sessions[0].agent_status = Some(AgentStatus {
                kind: status_kind.to_string(),
                note: "The synthetic task is complete.".to_string(),
                set_at: None,
                wait: None,
            });
            source
                .agent_statuses
                .insert(status_kind.to_string(), AgentStatusConfig { state });
        }

        let is_waiting = status_state == Some(AgentStatusState::Waiting);
        let mut expected = expected_response(
            "waiting",
            None,
            true,
            ExpectedSessionDetails {
                kind: None,
                category_when_not_later: "waiting",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["waitingForBackgroundTasks"] = serde_json::json!(true);
        expected["sessions"][0]["runningTaskCounts"] = one_background_task();
        if is_waiting {
            expected["sessions"][0]["activityStatus"] = serde_json::json!("waiting");
            expected["sessions"][0]["waitingReason"] =
                serde_json::json!("The synthetic task is complete.");
        }

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[case::without_background_task(false)]
    #[case::with_background_task(true)]
    #[tokio::test]
    async fn sessions_route_omits_the_wait_of_a_session_that_runs_again(
        mut source: TestSessionSource,
        #[case] has_background_task: bool,
    ) {
        source.sessions[0].status = SessionStatus::Running;
        if has_background_task {
            source.sessions[0]
                .pending_bg_task_ids
                .insert("fixture-task-id".to_string());
        }
        source.sessions[0].agent_status = Some(AgentStatus {
            kind: "external_wait".to_string(),
            note: "waiting for an external build".to_string(),
            set_at: None,
            wait: Some(AgentWait {
                targets: vec![WaitTarget::TqTask { number: 2 }],
                observed: Vec::new(),
                notified: true,
            }),
        });
        source.agent_statuses.insert(
            "external_wait".to_string(),
            AgentStatusConfig {
                state: AgentStatusState::Waiting,
            },
        );
        source.web_states[0].later_until = None;

        let mut expected = expected_response(
            "in_progress",
            None,
            true,
            ExpectedSessionDetails {
                kind: None,
                category_when_not_later: "in_progress",
                is_paused: false,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        if has_background_task {
            expected["sessions"][0]["runningTaskCounts"] = one_background_task();
        }

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    fn tq_task_wait() -> Option<AgentWait> {
        Some(AgentWait {
            targets: vec![WaitTarget::TqTask { number: 2 }],
            observed: Vec::new(),
            notified: true,
        })
    }

    fn tq_task_wait_view() -> Option<serde_json::Value> {
        Some(serde_json::json!({
            "targets": [{
                "id": "2",
                "kind": "tq_task",
                "reference": "2",
                "title": "tq-2",
                "url": null,
                "state": "waiting",
            }],
        }))
    }

    #[rstest]
    #[case::without_targets(None, None, false)]
    #[case::with_targets_already_notified(tq_task_wait(), tq_task_wait_view(), false)]
    #[case::with_a_background_task(tq_task_wait(), tq_task_wait_view(), true)]
    #[tokio::test]
    async fn sessions_route_exposes_what_a_stopped_waiting_session_waits_for(
        mut source: TestSessionSource,
        #[case] wait: Option<AgentWait>,
        #[case] agent_wait: Option<serde_json::Value>,
        #[case] has_background_task: bool,
    ) {
        source.sessions[0].status = SessionStatus::Stopped;
        if has_background_task {
            source.sessions[0]
                .pending_bg_task_ids
                .insert("fixture-task-id".to_string());
        }
        source.sessions[0].agent_status = Some(AgentStatus {
            kind: "external_wait".to_string(),
            note: "waiting for an external build".to_string(),
            set_at: None,
            wait,
        });
        source.agent_statuses.insert(
            "external_wait".to_string(),
            AgentStatusConfig {
                state: AgentStatusState::Waiting,
            },
        );
        source.web_states[0].later_until = None;

        let mut expected = expected_response(
            "waiting",
            None,
            true,
            ExpectedSessionDetails {
                kind: (!has_background_task).then_some("Stopped"),
                category_when_not_later: "waiting",
                is_paused: false,
                unread: !has_background_task,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["activityStatus"] = serde_json::json!("waiting");
        expected["sessions"][0]["waitingReason"] =
            serde_json::json!("waiting for an external build");
        if has_background_task {
            expected["sessions"][0]["waitingForBackgroundTasks"] = serde_json::json!(true);
            expected["sessions"][0]["runningTaskCounts"] = one_background_task();
        }
        if let Some(agent_wait) = agent_wait {
            expected["sessions"][0]["agentWait"] = agent_wait;
        }

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[case::waiting(AgentStatusInboxCase {
        session_status: SessionStatus::Paused,
        state: Some(AgentStatusState::Waiting),
        status_kind: Some("external_wait"),
        category: "waiting",
        activity_status: "waiting",
        waiting_reason: Some("waiting for an external build"),
        kind: None,
        is_paused: true,
        is_closed: false,
        is_sweep_signaled: false,
    })]
    #[case::user(AgentStatusInboxCase {
        session_status: SessionStatus::Paused,
        state: Some(AgentStatusState::User),
        status_kind: Some("needs_user"),
        category: "needs_action",
        activity_status: "stopped",
        waiting_reason: None,
        kind: Some("Stopped"),
        is_paused: true,
        is_closed: false,
        is_sweep_signaled: false,
    })]
    #[case::done(AgentStatusInboxCase {
        session_status: SessionStatus::Paused,
        state: Some(AgentStatusState::Done),
        status_kind: Some("work_finished"),
        category: "done",
        activity_status: "stopped",
        waiting_reason: None,
        kind: None,
        is_paused: true,
        is_closed: false,
        is_sweep_signaled: false,
    })]
    #[case::without_status(AgentStatusInboxCase {
        session_status: SessionStatus::Paused,
        state: None,
        status_kind: None,
        category: "done",
        activity_status: "stopped",
        waiting_reason: None,
        kind: None,
        is_paused: true,
        is_closed: false,
        is_sweep_signaled: false,
    })]
    #[case::ended_user_status(AgentStatusInboxCase {
        session_status: SessionStatus::Ended,
        state: Some(AgentStatusState::User),
        status_kind: Some("needs_user"),
        category: "done",
        activity_status: "stopped",
        waiting_reason: None,
        kind: None,
        is_paused: false,
        is_closed: false,
        is_sweep_signaled: false,
    })]
    #[case::closed_and_sweep_signaled(AgentStatusInboxCase {
        session_status: SessionStatus::Paused,
        state: None,
        status_kind: None,
        category: "done",
        activity_status: "stopped",
        waiting_reason: None,
        kind: None,
        is_paused: true,
        is_closed: true,
        is_sweep_signaled: true,
    })]
    #[tokio::test]
    async fn sessions_feed_exposes_wait_eligibility_for_paused_sessions(
        mut source: TestSessionSource,
        #[case] case: AgentStatusInboxCase<'static>,
    ) {
        source.sessions[0].status = case.session_status;
        source.sessions[0].sweep_signaled = case.is_sweep_signaled;
        source.web_states[0].later_until = None;
        if case.is_closed {
            source
                .closed_session_ids
                .insert("child-session".to_string());
        }
        if let Some(status_kind) = case.status_kind {
            source.sessions[0].agent_status = Some(AgentStatus {
                kind: status_kind.to_string(),
                note: "waiting for an external build".to_string(),
                set_at: None,
                wait: None,
            });
            source.agent_statuses.insert(
                status_kind.to_string(),
                AgentStatusConfig {
                    state: case.state.expect("status kind has a state"),
                },
            );
        }

        let mut expected = expected_response(
            case.category,
            None,
            true,
            ExpectedSessionDetails {
                kind: case.kind,
                category_when_not_later: case.category,
                is_paused: case.is_paused,
                unread: false,
                crit_url: None,
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["activityStatus"] = serde_json::json!(case.activity_status);
        if let Some(waiting_reason) = case.waiting_reason {
            expected["sessions"][0]["waitingReason"] = serde_json::json!(waiting_reason);
        }
        if case.session_status == SessionStatus::Ended {
            expected["sessions"][0]["isEnded"] = serde_json::json!(true);
        }
        if case.is_closed {
            expected["sessions"][0]["isClosed"] = serde_json::json!(true);
        }
        if case.is_sweep_signaled {
            expected["sessions"][0]["isSweepSignaled"] = serde_json::json!(true);
        }

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn sessions_route_exposes_the_reason_for_a_waiting_crit_review(
        mut source: TestSessionSource,
    ) {
        source.sessions[0].status = SessionStatus::Stopped;
        source.sessions[0]
            .pending_bg_task_ids
            .insert("fixture-task-id".to_string());
        source.sessions[0].crit_urls = vec!["https://crit.example/review/1".to_string()];
        source.sessions[0].agent_status = Some(AgentStatus {
            kind: "external_wait".to_string(),
            note: "Review the retry policy changes".to_string(),
            set_at: None,
            wait: None,
        });
        source.agent_statuses.insert(
            "external_wait".to_string(),
            AgentStatusConfig {
                state: AgentStatusState::Waiting,
            },
        );
        source.web_states[0].later_until = None;

        let mut expected = expected_response(
            "needs_action",
            None,
            true,
            ExpectedSessionDetails {
                kind: Some("Review"),
                category_when_not_later: "needs_action",
                is_paused: false,
                unread: false,
                crit_url: Some("https://crit.example/review/1"),
            },
            ExpectedSessionResponse {
                engine: "claude",
                work_type: None,
                work_type_nav_labels: serde_json::json!({}),
                updated_at: "1970-01-01T00:16:40Z",
                elapsed_seconds: 100,
                can_open_in_terminal: true,
            },
        );
        expected["sessions"][0]["waitingReason"] =
            serde_json::json!("Review the retry policy changes");
        expected["sessions"][0]["isWaitingForCritReview"] = serde_json::json!(true);
        expected["sessions"][0]["webUis"] = serde_json::json!([{
            "name": "crit",
            "url": "https://crit.example/review/1"
        }]);
        expected["sessions"][0]["waitingItems"] = waiting_since_last_activity("Review");
        expected["sessions"][0]["runningTaskCounts"] = one_background_task();

        assert_eq!(sessions_response(source).await, (StatusCode::OK, expected));
    }

    #[rstest]
    #[tokio::test]
    async fn sessions_route_returns_all_tasks_with_the_newest_open_task_as_primary(
        mut source: TestSessionSource,
    ) {
        source.task_links.insert(
            "child-session".to_string(),
            vec![
                LinkedSessionTask {
                    task_id: "open-task".to_string(),
                    task_number: 20,
                    task_title: "open task".to_string(),
                    parent_task_id: None,
                    is_closed: false,
                },
                LinkedSessionTask {
                    task_id: "completed-task".to_string(),
                    task_number: 19,
                    task_title: "completed task".to_string(),
                    parent_task_id: None,
                    is_closed: true,
                },
            ],
        );
        source.task_priorities = HashMap::from([
            ("completed-task".to_string(), Some(2)),
            ("open-task".to_string(), Some(1)),
        ]);
        source.task_updated_at = HashMap::from([(
            "completed-task".to_string(),
            DateTime::parse_from_rfc3339("2026-10-01T00:00:00Z")
                .expect("valid timestamp")
                .with_timezone(&Utc),
        )]);

        let (_, response) = sessions_response(source).await;
        let session = &response["sessions"][0];

        assert_eq!(
            (session["task"].clone(), session["tasks"].clone()),
            (
                serde_json::json!({
                    "id": "open-task",
                    "number": 20,
                    "title": "open task",
                    "priority": 1,
                    "isClosed": false,
                }),
                serde_json::json!([
                    {
                        "id": "open-task",
                        "number": 20,
                        "title": "open task",
                        "priority": 1,
                        "isClosed": false,
                    },
                    {
                        "id": "completed-task",
                        "number": 19,
                        "title": "completed task",
                        "priority": 2,
                        "isClosed": true,
                        "updatedAt": "2026-10-01T00:00:00Z",
                    },
                ]),
            ),
        );
    }

    #[rstest]
    #[case::linked_primary("completed-task", "completed-task")]
    #[case::unlinked_primary_uses_existing_order("missing-task", "open-task")]
    #[tokio::test]
    async fn sessions_route_uses_a_saved_primary_only_while_it_is_linked(
        mut source: TestSessionSource,
        #[case] saved_primary_task_id: &str,
        #[case] expected_primary_task_id: &str,
    ) {
        source.web_states[0].primary_task_id = Some(saved_primary_task_id.to_string());
        source.task_links.insert(
            "child-session".to_string(),
            vec![
                LinkedSessionTask {
                    task_id: "open-task".to_string(),
                    task_number: 20,
                    task_title: "open task".to_string(),
                    parent_task_id: None,
                    is_closed: false,
                },
                LinkedSessionTask {
                    task_id: "completed-task".to_string(),
                    task_number: 19,
                    task_title: "completed task".to_string(),
                    parent_task_id: None,
                    is_closed: true,
                },
            ],
        );
        source.task_priorities = HashMap::from([
            ("completed-task".to_string(), Some(2)),
            ("open-task".to_string(), Some(1)),
        ]);

        let (status, response) = sessions_response(source).await;

        assert_eq!(
            (status, response["sessions"][0]["task"]["id"].clone()),
            (StatusCode::OK, serde_json::json!(expected_primary_task_id)),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn sessions_route_marks_paused_sessions_without_changing_their_category(
        mut source: TestSessionSource,
    ) {
        source.sessions[0].status = SessionStatus::Paused;
        source.web_states[0].later_until = None;

        assert_eq!(
            sessions_response(source).await,
            (
                StatusCode::OK,
                expected_response(
                    "done",
                    None,
                    true,
                    ExpectedSessionDetails {
                        kind: None,
                        category_when_not_later: "done",
                        is_paused: true,
                        unread: false,
                        crit_url: None,
                    },
                    ExpectedSessionResponse {
                        engine: "claude",
                        work_type: None,
                        work_type_nav_labels: serde_json::json!({}),
                        updated_at: "1970-01-01T00:16:40Z",
                        elapsed_seconds: 100,
                        can_open_in_terminal: true,
                    },
                ),
            ),
        );
    }

    #[rstest]
    #[case::with_terminal(true)]
    #[case::without_terminal(false)]
    #[tokio::test]
    async fn sessions_route_returns_saved_later_and_today_state(
        mut source: TestSessionSource,
        #[case] can_open_in_terminal: bool,
    ) {
        if !can_open_in_terminal {
            source.sessions[0].tmux_info = None;
        }

        assert_eq!(
            sessions_response(source).await,
            (
                StatusCode::OK,
                expected_response(
                    "later",
                    Some("1970-01-01T01:18:20Z"),
                    true,
                    ExpectedSessionDetails {
                        kind: Some("Stopped"),
                        category_when_not_later: "needs_action",
                        is_paused: false,
                        unread: true,
                        crit_url: None,
                    },
                    ExpectedSessionResponse {
                        engine: "claude",
                        work_type: None,
                        work_type_nav_labels: serde_json::json!({}),
                        updated_at: "1970-01-01T00:16:40Z",
                        elapsed_seconds: 100,
                        can_open_in_terminal,
                    },
                ),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn sessions_route_restores_expired_later_sessions_to_their_category(
        mut source: TestSessionSource,
    ) {
        source.now = Utc.timestamp_opt(4_700, 0).unwrap();

        assert_eq!(
            sessions_response(source).await,
            (
                StatusCode::OK,
                expected_response(
                    "needs_action",
                    Some("1970-01-01T01:18:20Z"),
                    true,
                    ExpectedSessionDetails {
                        kind: Some("Stopped"),
                        category_when_not_later: "needs_action",
                        is_paused: false,
                        unread: true,
                        crit_url: None,
                    },
                    ExpectedSessionResponse {
                        engine: "claude",
                        work_type: None,
                        work_type_nav_labels: serde_json::json!({}),
                        updated_at: "1970-01-01T00:16:40Z",
                        elapsed_seconds: 3_700,
                        can_open_in_terminal: true,
                    },
                ),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn sessions_route_keeps_until_activity_later_until_the_session_changes(
        mut source: TestSessionSource,
    ) {
        source.web_states[0].until_activity = true;
        source.web_states[0].later_until = None;
        let before_change = source.clone();
        source.sessions[0].updated_at = Utc.timestamp_opt(1_001, 0).unwrap();

        assert_eq!(
            (
                sessions_response(before_change).await,
                sessions_response(source).await,
            ),
            (
                (
                    StatusCode::OK,
                    expected_response(
                        "later",
                        None,
                        true,
                        ExpectedSessionDetails {
                            kind: Some("Stopped"),
                            category_when_not_later: "needs_action",
                            is_paused: false,
                            unread: true,
                            crit_url: None,
                        },
                        ExpectedSessionResponse {
                            engine: "claude",
                            work_type: None,
                            work_type_nav_labels: serde_json::json!({}),
                            updated_at: "1970-01-01T00:16:40Z",
                            elapsed_seconds: 100,
                            can_open_in_terminal: true,
                        },
                    ),
                ),
                (
                    StatusCode::OK,
                    expected_response(
                        "needs_action",
                        None,
                        true,
                        ExpectedSessionDetails {
                            kind: Some("Stopped"),
                            category_when_not_later: "needs_action",
                            is_paused: false,
                            unread: true,
                            crit_url: None,
                        },
                        ExpectedSessionResponse {
                            engine: "claude",
                            work_type: None,
                            work_type_nav_labels: serde_json::json!({}),
                            updated_at: "1970-01-01T00:16:41Z",
                            elapsed_seconds: 100,
                            can_open_in_terminal: true,
                        },
                    ),
                ),
            ),
        );
    }
}
