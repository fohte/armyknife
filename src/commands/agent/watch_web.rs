mod actions;
mod approvals;
mod assets;
mod attachments;
mod blockers;
mod claude_defaults;
mod cliproxyapi;
mod codex_model_catalog;
mod directories;
mod draft_document_watcher;
mod enrichment_updates;
mod events;
pub(super) mod file_attachments;
mod freeze_profiler;
mod image_attachments;
mod interrupted;
mod limits;
mod messages;
mod model_options;
mod paths;
mod references;
mod repository_component;
mod repository_labels;
mod restart;
mod review_document;
mod rewind;
mod security;
mod session_enrichment;
mod session_id;
mod session_restart;
mod session_state;
mod session_store_watcher;
mod sessions;
mod shutdown_signal;
mod stale_session_cleanup;
mod tq_tasks;
mod until_done;
mod usage;
mod web_ui_proxy;
mod web_ui_relays;

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::future::Future;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, LazyLock};
use tokio::sync::{broadcast, mpsc, watch};

use anyhow::Result;
use axum::Router;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::any;
use clap::Args;
use include_dir::Dir;
use tokio::net::TcpListener;
use tower_http::compression::CompressionLayer;

use super::browser;
use super::error::CcError;
use crate::commands::agent::store;
use crate::commands::agent::types::Session;
use crate::commands::agent::watch_web::session_enrichment::SessionEnrichmentCache;
use crate::infra::tq::{TqEvent, TqEventSubscription};
use crate::shared::env_var::EnvVars;
use crate::shared::executable_replacement::{ExecutableIdentity, ReplacementWatch};
pub(super) use enrichment_updates::EnrichmentUpdates;
pub(super) use messages::finished_task_ids;
pub(super) use messages::queued_prompt::id_from_content as queued_prompt_id;
pub(super) use messages::queued_prompt::{
    RESEND_NOTICE, add_id_marker as add_queued_prompt_marker,
};
use session_store_watcher::SessionStoreWatcher;

#[derive(Args, Clone, PartialEq, Eq)]
pub struct WatchWebArgs {
    /// Port to listen on (0 lets the OS choose an available port)
    #[arg(long, default_value_t = LISTEN_PORT)]
    port: u16,
    /// Do not open the web UI in a browser
    #[arg(long)]
    no_open: bool,
}

const LISTEN_PORT: u16 = 4317;
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
pub(super) static SERVER_INSTANCE_ID: LazyLock<String> =
    LazyLock::new(|| uuid::Uuid::new_v4().to_string());

pub(super) fn last_message_id(session_id: &str, user_message: bool) -> Result<Option<String>> {
    messages::last_message_id(session_id, user_message)
}

fn is_invalid_session_id_error(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<CcError>()
        .is_some_and(|error| matches!(error, CcError::InvalidSessionId(_)))
}

fn ensure_port_allowed(port: u16, own_session_id: Option<&str>) -> Result<()> {
    if port == LISTEN_PORT && own_session_id.is_some() {
        anyhow::bail!(
            "Port {LISTEN_PORT} is reserved for the production watch-web server; use `--port 0` or another port."
        );
    }

    Ok(())
}

async fn start_web_ui_relay_manager_if_allowed<F, Fut, T>(
    is_agent_session: bool,
    start_manager: F,
) -> Option<T>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = T>,
{
    if is_agent_session {
        return None;
    }

    Some(start_manager().await)
}

fn restart_args_with_port(args: impl IntoIterator<Item = OsString>, port: u16) -> Vec<OsString> {
    let mut args = args.into_iter().peekable();
    let mut restart_args = Vec::new();
    while let Some(arg) = args.next() {
        if arg == OsStr::new("--port") {
            args.next();
        } else if arg.to_string_lossy().starts_with("--port=") {
            continue;
        } else {
            restart_args.push(arg);
        }
    }
    restart_args.push(OsString::from("--port"));
    restart_args.push(OsString::from(port.to_string()));
    restart_args
}

async fn bind_listener(port: u16) -> Result<(TcpListener, SocketAddr)> {
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await?;
    let address = listener.local_addr()?;
    Ok((listener, address))
}

fn watch_web_url(address: SocketAddr) -> String {
    format!("http://{address}")
}

fn open_browser_on_startup(
    args: &WatchWebArgs,
    is_restarted_process: bool,
    url: &str,
    open_url: impl FnOnce(&str) -> std::io::Result<()>,
) {
    if !args.no_open
        && !is_restarted_process
        && let Err(error) = open_url(url)
    {
        eprintln!("Could not open a browser automatically: {error}");
    }
}

struct SessionStoreWatch {
    events: tokio::sync::broadcast::Receiver<()>,
    available: bool,
    sessions_dir: Option<std::path::PathBuf>,
}

trait TqEventReceiver: Send {
    fn recv(&mut self) -> impl Future<Output = Option<TqEvent>> + Send + '_;
}

impl TqEventReceiver for TqEventSubscription {
    fn recv(&mut self) -> impl Future<Output = Option<TqEvent>> + Send + '_ {
        TqEventSubscription::recv(self)
    }
}

#[cfg(test)]
impl TqEventReceiver for tokio::sync::mpsc::Receiver<TqEvent> {
    fn recv(&mut self) -> impl Future<Output = Option<TqEvent>> + Send + '_ {
        tokio::sync::mpsc::Receiver::recv(self)
    }
}

async fn forward_tq_events<E: TqEventReceiver + 'static>(
    events: E,
    shutdown: watch::Receiver<bool>,
    read_store: store::WatchWebReadStore,
    cache: SessionEnrichmentCache,
    session_store_events: broadcast::Receiver<()>,
    resume_pending: actions::PendingSessionResumes,
    session_action_locks: actions::SessionActionLocks,
) {
    let runtime = actions::live_until_done_runtime();
    let (approval_wakeup, approval_wakeups) = mpsc::channel(1);
    match store::sessions_dir() {
        Ok(sessions_dir) => {
            tokio::spawn(approvals::run_poller(
                sessions_dir,
                cache.clone(),
                approval_wakeup,
                session_store_events.resubscribe(),
                shutdown.clone(),
            ));
        }
        Err(error) => tracing::warn!(%error, "failed to locate sessions for approval waits"),
    }
    forward_tq_events_with_handler(
        events,
        approval_wakeups,
        shutdown,
        cache,
        session_store_events,
        resume_pending,
        session_action_locks,
        move |cache, session_store_events, resume_pending, session_action_locks| {
            let runtime = Arc::clone(&runtime);
            let read_store = read_store.clone();
            async move {
                until_done::handle_waits(
                    &cache,
                    read_store,
                    session_store_events,
                    resume_pending,
                    runtime,
                    session_action_locks,
                )
                .await;
            }
        },
    )
    .await;
}

#[expect(
    clippy::too_many_arguments,
    reason = "Keep event sources and worker dependencies explicit so tests can drive each one"
)]
async fn forward_tq_events_with_handler<E, H, Fut>(
    mut events: E,
    mut approval_wakeups: mpsc::Receiver<()>,
    mut shutdown: watch::Receiver<bool>,
    cache: SessionEnrichmentCache,
    mut session_store_events: broadcast::Receiver<()>,
    resume_pending: actions::PendingSessionResumes,
    session_action_locks: actions::SessionActionLocks,
    handle_waits: H,
) where
    E: TqEventReceiver + 'static,
    H: Fn(
            SessionEnrichmentCache,
            broadcast::Receiver<()>,
            actions::PendingSessionResumes,
            actions::SessionActionLocks,
        ) -> Fut
        + Clone
        + Send
        + Sync
        + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    if *shutdown.borrow() {
        return;
    }
    let (until_done_wakeup, mut until_done_wakeups) = mpsc::channel(1);
    let until_done_cache = cache.clone();
    let until_done_session_events = session_store_events.resubscribe();
    let until_done_resume_pending = resume_pending;
    let until_done_session_action_locks = session_action_locks;
    let _until_done_worker = tokio::spawn(async move {
        while until_done_wakeups.recv().await.is_some() {
            handle_waits.clone()(
                until_done_cache.clone(),
                until_done_session_events.resubscribe(),
                until_done_resume_pending.clone(),
                until_done_session_action_locks.clone(),
            )
            .await;
        }
    });
    let mut session_store_watcher_open = true;
    loop {
        tokio::select! {
            _ = shutdown.changed() => break,
            Some(()) = approval_wakeups.recv() => {
                let _ = until_done_wakeup.try_send(());
            }
            event = events.recv() => match event {
                Some(event) => {
                    cache.apply_tq_event(&event).await;
                    if until_done::should_handle_tq_event(&event) {
                        until_done::invalidate_blockers_for_tq_event(&event, &cache).await;
                        let _ = until_done_wakeup.try_send(());
                    }
                }
                None => break,
            },
            store_event = session_store_events.recv(), if session_store_watcher_open => match store_event {
                Ok(()) | Err(broadcast::error::RecvError::Lagged(_)) => {
                    let _ = until_done_wakeup.try_send(());
                }
                Err(broadcast::error::RecvError::Closed) => session_store_watcher_open = false,
            },
        }
    }
}

pub async fn run(args: &WatchWebArgs) -> Result<()> {
    let own_session_id = EnvVars::load().own_session_id();
    ensure_port_allowed(args.port, own_session_id.as_deref())?;
    let is_agent_session = own_session_id.is_some();
    let sessions_dir = store::sessions_dir()?;
    let read_store = store::WatchWebReadStore::open(&sessions_dir);
    let session_store_watcher = SessionStoreWatcher::start_or_warn(&sessions_dir);
    let session_store_watcher_available = session_store_watcher.is_some();

    let executable = std::env::current_exe()?;
    let mut replacement = ReplacementWatch::start(&executable)?;
    let (listener, address) = bind_listener(args.port).await?;
    ensure_port_allowed(address.port(), own_session_id.as_deref())?;
    let restart_args = restart_args_with_port(std::env::args_os().skip(1), address.port());
    let url = watch_web_url(address);
    println!("Agent Watch Web UI: {url}");
    open_browser_on_startup(
        args,
        restart::is_restarted_process(),
        &url,
        browser::open_url,
    );

    let mut listener = listener;
    let session_action_locks = actions::SessionActionLocks::default();
    let command_runs = actions::CommandRuns::default();
    let finished_runs_path = actions::finished_runs_path();
    let running_runs_path = actions::running_runs_path();
    if finished_runs_path.is_none() {
        tracing::warn!("command results are not kept across restarts without a state directory");
    }
    // Before serving, so that no request for a run of before the restart misses it.
    if restart::is_restarted_process() {
        if let Some(path) = &finished_runs_path {
            command_runs.restore_finished(path);
        }
        if let Some(path) = &running_runs_path {
            command_runs.restore_running(path).await;
        }
    }
    // Also before serving, while no message has a sender in this process. A development process
    // would take those of the main one for lost.
    if !is_agent_session {
        actions::spawn_settle_lost_prompts(&sessions_dir);
    }
    loop {
        let (restart_sender, restart_receiver) = watch::channel(false);
        let mut shutdown_receiver = restart_sender.subscribe();
        let relay_sessions_dir = sessions_dir.clone();
        let server_sessions_dir = sessions_dir.clone();
        let session_store_events =
            SessionStoreWatcher::subscribe_or_closed(session_store_watcher.as_ref());
        let relay_session_store_events = session_store_events.resubscribe();
        let server_read_store = read_store.clone();
        let server_session_action_locks = session_action_locks.clone();
        let server_command_runs = command_runs.clone();
        let watch_web_server = async move {
            let (relay_shutdown_sender, relay_shutdown_receiver) = watch::channel(false);
            // Relay registrations are shared, so a development process must not reconcile them.
            let relay_task = start_web_ui_relay_manager_if_allowed(is_agent_session, || {
                web_ui_relays::WebUiRelays::new(relay_sessions_dir, server_read_store.clone())
                    .start(relay_shutdown_receiver.clone(), relay_session_store_events)
            })
            .await;
            let output_shutdown_receiver = relay_shutdown_receiver.clone();
            let cleanup_task = stale_session_cleanup::start();
            let shutdown_signal_sender = relay_shutdown_sender.clone();
            let result = axum::serve(
                listener,
                app(
                    server_read_store,
                    restart_receiver,
                    SessionStoreWatch {
                        events: session_store_events,
                        available: session_store_watcher_available,
                        sessions_dir: Some(server_sessions_dir),
                    },
                    output_shutdown_receiver,
                    crate::infra::tq::subscribe_events(),
                    server_session_action_locks,
                    server_command_runs,
                ),
            )
            .with_graceful_shutdown(async move {
                tokio::select! {
                    _ = shutdown_receiver.changed() => {}
                    _ = shutdown_signal::process_shutdown_signal() => {}
                }
                shutdown_signal_sender.send_replace(true);
            })
            .await;
            relay_shutdown_sender.send_replace(true);
            if let Err(error) = cleanup_task.await {
                tracing::warn!(%error, "stale session cleanup task failed to stop");
            }
            if let Some(relay_task) = relay_task
                && let Err(error) = relay_task.await
            {
                tracing::warn!(%error, "web UI relay manager failed to stop");
            }
            result
        };
        let server = watch_web_server;
        let outcome = restart::wait_for_server_or_restart(
            server,
            async {
                replacement.replaced().await;
                command_runs.close_for_handover().await;
            },
            restart_sender,
            restart::SERVER_SHUTDOWN_TIMEOUT,
        )
        .await?;
        match outcome {
            restart::ServerOutcome::Exited => return Ok(()),
            restart::ServerOutcome::Restart => {
                crate::shared::run_journal::clear_watch_web_signal_handlers_ready();
                if let Some(path) = &finished_runs_path {
                    command_runs.save_finished(path);
                }
                // Replacing without this file would leave the running commands with no way to
                // stop them or to get their results.
                let restarted = command_runs
                    .save_running(running_runs_path.as_deref())
                    .and_then(|()| {
                        restart::exec_replacement(&executable, replacement.identity, &restart_args)
                    });
                if let Err(error) = restarted {
                    eprintln!("Could not restart the Agent Watch Web UI: {error}");
                    if let Ok(identity) = ExecutableIdentity::read(&executable) {
                        replacement.identity = identity;
                    }
                }
                listener = bind_listener(address.port()).await?.0;
                command_runs.reopen();
            }
        }
    }
}

fn app(
    read_store: store::WatchWebReadStore,
    restart_signal: watch::Receiver<bool>,
    session_store_watch: SessionStoreWatch,
    output_shutdown_signal: watch::Receiver<bool>,
    tq_events: Option<TqEventSubscription>,
    session_action_locks: actions::SessionActionLocks,
    command_runs: actions::CommandRuns,
) -> Router {
    let session_store = read_store.clone();
    let user_marker_store = read_store.clone();
    let queued_prompt_store = read_store.clone();
    let peer_out_message_store = read_store.clone();
    let proposal_store = read_store.clone();
    let todo_store = read_store.clone();
    let pending_cards_store = read_store.clone();
    let permission_request_store = read_store.clone();
    let permission_denied_store = read_store.clone();
    let settled_permission_store = read_store.clone();
    let agent_file_store = read_store.clone();
    let session_list_store = read_store.clone();
    app_with_assets_and_queued_prompt_loaders_and_restart_signal(
        &assets::DIST,
        read_store,
        move |session_id| session_store.load_session(session_id),
        move |session_id| user_marker_store.watch_web_user_marker(session_id),
        messages::RouteLoaders::new(
            move |session_id| queued_prompt_store.watch_web_queued_prompts(session_id),
            move |session_id| peer_out_message_store.watch_web_peer_out_messages(session_id),
            store::mark_watch_web_queued_prompts_resolved,
            move |session_id| proposal_store.agent_proposals(session_id),
        )
        .with_process_liveness_loaders(
            |session_id| {
                crate::commands::agent::claude_registry::load_peer_connection(session_id)
                    .map(|connection| connection.pid)
            },
            crate::infra::process::is_process_alive,
        )
        .with_until_done_result_loader(|session_id| {
            let sessions_dir = store::sessions_dir()?;
            let session_ids = vec![session_id.to_owned()];
            store::watch_web_until_done_results_from(&sessions_dir, &session_ids)
                .map(|results| results.into_iter().map(|(_, result)| result).collect())
        })
        .with_todo_loader(move |session_id| todo_store.agent_todos(session_id))
        .with_pending_descendant_cards_loader(move |session_ids| {
            let mut cards_by_session: HashMap<String, messages::PendingSessionCards> =
                HashMap::new();
            for proposal in pending_cards_store.pending_agent_proposals_for_sessions(session_ids)? {
                cards_by_session
                    .entry(proposal.session_id.clone())
                    .or_default()
                    .proposals
                    .push(proposal);
            }
            for todo in pending_cards_store.pending_agent_todos_for_sessions(session_ids)? {
                cards_by_session
                    .entry(todo.session_id.clone())
                    .or_default()
                    .todos
                    .push(todo);
            }
            Ok(cards_by_session)
        })
        .with_permission_request_data_loader(move |session_id, request_id| {
            permission_request_store.permission_request_data(session_id, request_id)
        })
        .with_settled_permission_request_loader(move |session_id| {
            settled_permission_store.settled_permission_requests(session_id)
        })
        .with_permission_denied_loader(move |session_id| {
            permission_denied_store.permission_denied_operations(session_id)
        })
        .with_agent_file_loader(move |session_id| agent_file_store.agent_files(session_id))
        .with_agent_file_storage_root_loader(|| super::file::storage_root().ok())
        .with_background_task_loader(messages::registered_background_tasks)
        .with_session_list_loader(move || session_list_store.list_all_sessions())
        .with_vibe_context(
            crate::shared::config::load_config_or_default,
            crate::commands::agent::vibe::repo_identity_for_path,
        ),
        restart_signal,
        session_store_watch,
        output_shutdown_signal,
        tq_events,
        session_action_locks,
        command_runs,
    )
}

#[cfg(test)]
fn app_with_assets(dist: &'static Dir<'static>, read_store: store::WatchWebReadStore) -> Router {
    app_with_assets_and_loader(
        dist,
        read_store,
        store::load_session,
        store::watch_web_user_marker,
    )
}

#[cfg(test)]
fn app_with_assets_and_loader(
    dist: &'static Dir<'static>,
    read_store: store::WatchWebReadStore,
    load_session: impl Fn(&str) -> anyhow::Result<Option<Session>> + Send + Sync + 'static,
    load_user_marker: impl Fn(&str) -> anyhow::Result<Option<String>> + Send + Sync + 'static,
) -> Router {
    app_with_assets_and_loader_and_restart_signal(
        dist,
        read_store,
        load_session,
        load_user_marker,
        watch::channel(false).1,
    )
}

#[cfg(test)]
fn app_with_assets_and_loader_and_restart_signal(
    dist: &'static Dir<'static>,
    read_store: store::WatchWebReadStore,
    load_session: impl Fn(&str) -> anyhow::Result<Option<Session>> + Send + Sync + 'static,
    load_user_marker: impl Fn(&str) -> anyhow::Result<Option<String>> + Send + Sync + 'static,
    restart_signal: watch::Receiver<bool>,
) -> Router {
    app_with_assets_and_queued_prompt_loaders_and_restart_signal(
        dist,
        read_store,
        load_session,
        load_user_marker,
        messages::RouteLoaders::new(
            |_| Ok(Vec::new()),
            |_| Ok(Vec::new()),
            |_, _| Ok(()),
            |_| Ok(Vec::new()),
        ),
        restart_signal,
        SessionStoreWatch {
            events: tokio::sync::broadcast::channel(1).1,
            available: true,
            sessions_dir: None,
        },
        watch::channel(false).1,
        None,
        actions::SessionActionLocks::default(),
        actions::CommandRuns::default(),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Keep router dependencies explicit for tq events and server-scoped action locks"
)]
fn app_with_assets_and_queued_prompt_loaders_and_restart_signal(
    dist: &'static Dir<'static>,
    read_store: store::WatchWebReadStore,
    load_session: impl Fn(&str) -> anyhow::Result<Option<Session>> + Send + Sync + 'static,
    load_user_marker: impl Fn(&str) -> anyhow::Result<Option<String>> + Send + Sync + 'static,
    loaders: messages::RouteLoaders,
    restart_signal: watch::Receiver<bool>,
    session_store_watch: SessionStoreWatch,
    output_shutdown_signal: watch::Receiver<bool>,
    tq_events: Option<TqEventSubscription>,
    session_action_locks: actions::SessionActionLocks,
    command_runs: actions::CommandRuns,
) -> Router {
    let SessionStoreWatch {
        events: session_store_events,
        available: session_store_watcher_available,
        sessions_dir,
    } = session_store_watch;
    let until_done_session_store_events = session_store_events.resubscribe();
    let enrichment_updates = EnrichmentUpdates::new();
    let resume_pending = actions::PendingSessionResumes::new(enrichment_updates.clone());
    let session_enrichment = SessionEnrichmentCache::new(enrichment_updates.clone());
    let restart_retries = actions::RestartWhenIdleRetryScheduler::default();
    if let Some(sessions_dir) = sessions_dir {
        let store = read_store.clone();
        tokio::spawn(session_enrichment.clone().poll_open_pull_requests(
            move || store.list_all_sessions(),
            output_shutdown_signal.clone(),
        ));
        actions::spawn_restart_when_idle(
            sessions_dir,
            session_store_events.resubscribe(),
            output_shutdown_signal.clone(),
            resume_pending.clone(),
            session_action_locks.clone(),
            restart_retries.clone(),
        );
    }
    if let Some(tq_events) = tq_events {
        tokio::spawn(forward_tq_events(
            tq_events,
            output_shutdown_signal.clone(),
            read_store.clone(),
            session_enrichment.clone(),
            until_done_session_store_events,
            resume_pending.clone(),
            session_action_locks.clone(),
        ));
    }
    let events_command_runs = command_runs.clone();
    let api = Router::new()
        .merge(actions::router_with_restart_dependencies(
            read_store.clone(),
            loaders.clone(),
            resume_pending,
            session_enrichment.clone(),
            session_action_locks.clone(),
            command_runs,
            restart_retries,
            Some(output_shutdown_signal.clone()),
        ))
        .merge(session_state::router(
            read_store.clone(),
            session_enrichment.clone(),
            session_action_locks.clone(),
        ))
        .merge(references::router(
            sessions::ReferencedSessions::new(
                read_store.clone(),
                session_enrichment.clone(),
                loaders.clone(),
            ),
            read_store.clone(),
        ))
        .merge(sessions::router(
            read_store.clone(),
            session_enrichment,
            loaders.clone(),
        ))
        .merge(freeze_profiler::router())
        .merge(directories::router(read_store.clone()))
        .merge(model_options::router())
        .merge(repository_labels::router())
        .merge(tq_tasks::router())
        .merge(events::router(
            read_store,
            enrichment_updates,
            restart_signal,
            session_store_events,
            session_store_watcher_available,
            events_command_runs,
        ))
        .merge(messages::routes_with_proposals_and_peer_out_messages(
            load_session,
            load_user_marker,
            loaders.with_shutdown_signal(output_shutdown_signal),
        ))
        .merge(review_document::router())
        .merge(file_attachments::routes())
        .merge(image_attachments::routes())
        .fallback(api_not_found);

    Router::new()
        .nest("/api", api)
        .route("/api/", any(api_not_found))
        .fallback(move |request: axum::extract::Request| async move {
            assets::serve_from(request.uri(), dist, &SERVER_INSTANCE_ID, SERVER_VERSION)
        })
        .layer(axum::middleware::from_fn(security::validate_request))
        .layer(compression_layer())
}

fn compression_layer() -> CompressionLayer {
    CompressionLayer::new().gzip(true)
}

async fn api_not_found() -> impl IntoResponse {
    (StatusCode::NOT_FOUND, "API route not found")
}

#[cfg(test)]
mod tests {
    use axum::body::{Body, to_bytes};
    use axum::http::header::{CACHE_CONTROL, CONTENT_ENCODING, CONTENT_TYPE, HOST, ORIGIN};
    use axum::http::{Request, Response, StatusCode};
    use axum::response::sse::{Event, Sse};
    use clap::Parser;
    use flate2::read::GzDecoder;
    use futures_util::stream::{self, StreamExt};
    use include_dir::{Dir, include_dir};
    use indoc::indoc;
    use rstest::{fixture, rstest};
    use std::ffi::OsString;
    use std::io::Read;
    use std::net::{IpAddr, Ipv4Addr};
    use std::time::Duration;
    use tempfile::TempDir;
    use tokio::sync::watch;
    use tower::ServiceExt;

    use super::messages::{BackgroundTask, BackgroundTaskKind, RouteLoaders};
    use super::{
        EnrichmentUpdates, LISTEN_PORT, SessionEnrichmentCache, SessionStoreWatch, app,
        app_with_assets, app_with_assets_and_loader,
        app_with_assets_and_queued_prompt_loaders_and_restart_signal, bind_listener,
        compression_layer, ensure_port_allowed, forward_tq_events_with_handler,
        open_browser_on_startup, restart_args_with_port, start_web_ui_relay_manager_if_allowed,
        watch_web_url,
    };
    use crate::cli::{Cli, Commands};

    use crate::commands::agent::AgentCommands;
    use crate::commands::agent::store::WatchWebReadStore;
    use crate::commands::agent::types::{Engine, Session};
    use crate::infra::tq::TqEvent;

    static TEST_DIST: Dir<'static> =
        include_dir!("$CARGO_MANIFEST_DIR/src/commands/agent/watch_web/test_assets");

    struct IsolatedReadStore {
        _sessions_dir: TempDir,
        store: WatchWebReadStore,
    }

    #[fixture]
    fn isolated_read_store() -> IsolatedReadStore {
        let sessions_dir = tempfile::tempdir().expect("temporary sessions directory should exist");
        let store = WatchWebReadStore::open(sessions_dir.path());
        IsolatedReadStore {
            _sessions_dir: sessions_dir,
            store,
        }
    }

    #[tokio::test]
    async fn tq_event_forwarder_applies_events_and_stops_on_shutdown() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let cache = SessionEnrichmentCache::new(updates);
        let (event_sender, event_receiver) = tokio::sync::mpsc::channel(1);
        let (waits_sender, mut waits_receiver) = tokio::sync::mpsc::channel(1);
        let (_store_event_sender, store_event_receiver) = tokio::sync::broadcast::channel(1);
        let (shutdown_sender, shutdown_receiver) = tokio::sync::watch::channel(false);
        let consumer = tokio::spawn(forward_tq_events_with_handler(
            event_receiver,
            tokio::sync::mpsc::channel(1).1,
            shutdown_receiver,
            cache,
            store_event_receiver,
            super::actions::PendingSessionResumes::new(EnrichmentUpdates::new()),
            super::actions::SessionActionLocks::default(),
            move |_, _, _, _| {
                let waits_sender = waits_sender.clone();
                async move {
                    let _ = waits_sender.send(()).await;
                }
            },
        ));

        let event_sent = event_sender.send(TqEvent::Connected).await.is_ok();
        let event_applied = tokio::time::timeout(Duration::from_secs(1), receiver.changed())
            .await
            .is_ok_and(|changed| changed.is_ok());
        let wait_handler_called =
            tokio::time::timeout(Duration::from_secs(1), waits_receiver.recv())
                .await
                .is_ok_and(|received| received == Some(()));
        shutdown_sender.send_replace(true);
        let consumer_stopped = tokio::time::timeout(Duration::from_secs(1), consumer)
            .await
            .is_ok_and(|result| result.is_ok());

        assert_eq!(
            (
                event_sent,
                event_applied,
                wait_handler_called,
                consumer_stopped,
            ),
            (true, true, true, true),
        );
    }

    #[rstest]
    #[case::agent_session_cannot_use_production_port(LISTEN_PORT, Some("fixture-session"), false)]
    #[case::production_port_outside_agent_session(LISTEN_PORT, None, true)]
    #[case::ephemeral_port_in_agent_session(0, Some("fixture-session"), true)]
    #[case::custom_port_in_agent_session(4318, Some("fixture-session"), true)]
    fn watch_web_port_guard_reserves_production_port(
        #[case] port: u16,
        #[case] own_session_id: Option<&str>,
        #[case] expected_is_ok: bool,
    ) {
        assert_eq!(
            ensure_port_allowed(port, own_session_id).is_ok(),
            expected_is_ok
        );
    }

    #[rstest]
    #[case::production_process(false, true)]
    #[case::agent_session(true, false)]
    #[tokio::test]
    async fn agent_sessions_do_not_start_the_shared_web_ui_relay_manager(
        #[case] is_agent_session: bool,
        #[case] expected_to_start: bool,
    ) {
        let mut manager_started = false;
        let manager = start_web_ui_relay_manager_if_allowed(is_agent_session, || async {
            manager_started = true;
        })
        .await;

        assert_eq!(
            (manager.is_some(), manager_started),
            (expected_to_start, expected_to_start)
        );
    }

    #[rstest]
    #[case::uses_default_port(&["a", "agent", "watch-web"], LISTEN_PORT)]
    #[case::accepts_ephemeral_port(&["a", "agent", "watch-web", "--port", "0"], 0)]
    #[case::accepts_custom_port(&["a", "agent", "watch-web", "--port", "4318"], 4318)]
    #[case::accepts_explicit_production_port(&["a", "agent", "watch-web", "--port", "4317"], LISTEN_PORT)]
    fn watch_web_port_cli_parses_arguments(#[case] argv: &[&str], #[case] expected_port: u16) {
        let parsed = Cli::try_parse_from(argv).unwrap();
        let args = match parsed.command {
            Commands::Agent(AgentCommands::WatchWeb(args)) => args,
            _ => panic!("watch-web arguments should parse"),
        };

        assert_eq!(args.port, expected_port);
    }

    #[test]
    fn watch_web_port_cli_rejects_explicit_production_port_in_an_agent_session() {
        let parsed = Cli::try_parse_from(["a", "agent", "watch-web", "--port", "4317"]).unwrap();
        let args = match parsed.command {
            Commands::Agent(AgentCommands::WatchWeb(args)) => args,
            _ => panic!("watch-web arguments should parse"),
        };

        assert_eq!(
            ensure_port_allowed(args.port, Some("fixture-session"))
                .err()
                .map(|error| error.to_string()),
            Some(
                "Port 4317 is reserved for the production watch-web server; use `--port 0` or another port."
                    .to_owned()
            )
        );
    }

    #[tokio::test]
    async fn watch_web_port_zero_binds_loopback_and_reports_the_selected_port() {
        let (_listener, address) = bind_listener(0).await.unwrap();
        let url = watch_web_url(address);

        assert_eq!(
            (address.ip(), address.port() > 0, url),
            (
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                true,
                format!("http://127.0.0.1:{}", address.port())
            )
        );
    }

    #[rstest]
    #[case::inline_port_form(vec![
        OsString::from("agent"),
        OsString::from("watch-web"),
        OsString::from("--port=0"),
        OsString::from("--no-open"),
    ])]
    #[case::separate_port_form(vec![
        OsString::from("agent"),
        OsString::from("watch-web"),
        OsString::from("--port"),
        OsString::from("0"),
        OsString::from("--no-open"),
    ])]
    fn watch_web_port_restart_arguments_keep_the_bound_port(#[case] args: Vec<OsString>) {
        assert_eq!(
            restart_args_with_port(args, 43_210),
            [
                OsString::from("agent"),
                OsString::from("watch-web"),
                OsString::from("--no-open"),
                OsString::from("--port"),
                OsString::from("43210"),
            ]
        );
    }

    #[fixture]
    fn fixture_session() -> Session {
        serde_json::from_value(serde_json::json!({
            "session_id": "fixture-session",
            "cwd": "/fixture/project",
            "status": "ended",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_message": null,
        }))
        .unwrap()
    }

    #[rstest]
    #[case::opens_browser_by_default(&["a", "agent", "watch-web"], false, Some("http://127.0.0.1:12345"))]
    #[case::does_not_open_browser_when_requested(
        &["a", "agent", "watch-web", "--no-open"],
        false,
        None
    )]
    #[case::does_not_reopen_browser_after_restart(
        &["a", "agent", "watch-web"],
        true,
        None
    )]
    fn test_no_open_flag(
        #[case] argv: &[&str],
        #[case] is_restarted_process: bool,
        #[case] expected_opened_url: Option<&str>,
    ) {
        let parsed = Cli::try_parse_from(argv).unwrap();
        let args = match parsed.command {
            Commands::Agent(AgentCommands::WatchWeb(args)) => args,
            _ => panic!("watch-web arguments should parse"),
        };
        let mut opened_url = None;
        open_browser_on_startup(
            &args,
            is_restarted_process,
            "http://127.0.0.1:12345",
            |url| {
                opened_url = Some(url.to_owned());
                Ok(())
            },
        );

        assert_eq!(opened_url.as_deref(), expected_opened_url);
    }

    #[rstest]
    #[case::api_root(
        "/api",
        StatusCode::NOT_FOUND,
        Some("text/plain; charset=utf-8"),
        "API route not found"
    )]
    #[case::api_trailing_slash(
        "/api/",
        StatusCode::NOT_FOUND,
        Some("text/plain; charset=utf-8"),
        "API route not found"
    )]
    #[case::unknown_api_path(
        "/api/unimplemented",
        StatusCode::NOT_FOUND,
        Some("text/plain; charset=utf-8"),
        "API route not found"
    )]
    #[case::api_prefix_lookalike(
        "/apifoo",
        StatusCode::OK,
        Some("text/html"),
        include_str!("watch_web/test_assets/index.html")
    )]
    #[tokio::test]
    async fn only_api_paths_use_the_api_fallback(
        #[case] uri: &str,
        #[case] expected_status: StatusCode,
        #[case] expected_content_type: Option<&str>,
        #[case] expected_body: &str,
        isolated_read_store: IsolatedReadStore,
    ) {
        let response = app_with_assets(&TEST_DIST, isolated_read_store.store)
            .oneshot(request("GET", uri, "localhost", None))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response).await,
            (
                expected_status,
                expected_content_type.map(str::to_owned),
                expected_body.to_owned(),
            )
        );
    }

    #[rstest]
    #[case::untrusted_host_get(
        (
            "GET",
            "/",
            "localhost..evil.com",
            None,
            StatusCode::FORBIDDEN,
            None,
            "",
        )
    )]
    #[case::post_without_origin(
        (
            "POST",
            "/api/x",
            "localhost",
            None,
            StatusCode::FORBIDDEN,
            None,
            "",
        )
    )]
    #[case::matching_origin_reaches_api_router(
        (
            "POST",
            "/api/x",
            "localhost",
            Some("http://localhost"),
            StatusCode::NOT_FOUND,
            Some("text/plain; charset=utf-8"),
            "API route not found",
        )
    )]
    #[case::action_route_rejects_missing_origin(
        (
            "POST",
            "/api/sessions/not-found/focus",
            "localhost",
            None,
            StatusCode::FORBIDDEN,
            None,
            "",
        )
    )]
    #[tokio::test]
    async fn request_security_is_applied_by_the_router(
        #[case] case: (
            &str,
            &str,
            &str,
            Option<&str>,
            StatusCode,
            Option<&str>,
            &str,
        ),
        isolated_read_store: IsolatedReadStore,
    ) {
        let (method, uri, host, origin, expected_status, expected_content_type, expected_body) =
            case;
        let response = app(
            isolated_read_store.store,
            watch::channel(false).1,
            SessionStoreWatch {
                events: tokio::sync::broadcast::channel(1).1,
                available: true,
                sessions_dir: None,
            },
            watch::channel(false).1,
            None,
            super::actions::SessionActionLocks::default(),
            super::actions::CommandRuns::default(),
        )
        .oneshot(request(method, uri, host, origin))
        .await
        .unwrap();

        assert_eq!(
            response_snapshot(response).await,
            (
                expected_status,
                expected_content_type.map(str::to_owned),
                expected_body.to_owned(),
            )
        );
    }

    #[rstest]
    #[tokio::test]
    async fn references_route_answers_a_request_for_nothing(
        isolated_read_store: IsolatedReadStore,
    ) {
        let request = Request::builder()
            .method("POST")
            .uri("/api/references")
            .header(HOST, "localhost")
            .header(ORIGIN, "http://localhost")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .unwrap();

        let response = app(
            isolated_read_store.store,
            watch::channel(false).1,
            SessionStoreWatch {
                events: tokio::sync::broadcast::channel(1).1,
                available: true,
                sessions_dir: None,
            },
            watch::channel(false).1,
            None,
            super::actions::SessionActionLocks::default(),
            super::actions::CommandRuns::default(),
        )
        .oneshot(request)
        .await
        .unwrap();

        assert_eq!(
            response_snapshot(response).await,
            (
                StatusCode::OK,
                Some("application/json".to_owned()),
                r#"{"sessions":[],"files":[],"tasks":{"found":[],"failed":[]},"taskIds":{"found":[],"failed":[]},"taskSessions":{"found":[],"failed":[]},"github":{"found":[],"failed":[]},"cards":{"found":[],"failed":[]}}"#
                    .to_owned(),
            )
        );
    }

    #[rstest]
    #[case::known_session(
        "/api/sessions/fixture-session/messages",
        StatusCode::OK,
        Some("application/json"),
        r#"{"messages":[],"backgroundTasks":[],"start":0,"total":0,"hasUnansweredProposal":false,"activeQuestionIndex":null}"#
    )]
    #[case::unknown_session(
        "/api/sessions/unregistered-session/messages",
        StatusCode::NOT_FOUND,
        None,
        ""
    )]
    #[tokio::test]
    async fn messages_route_returns_session_messages_or_not_found(
        #[case] uri: &str,
        #[case] expected_status: StatusCode,
        #[case] expected_content_type: Option<&str>,
        #[case] expected_body: &str,
        fixture_session: Session,
        isolated_read_store: IsolatedReadStore,
    ) {
        let router = app_with_assets_and_loader(
            &TEST_DIST,
            isolated_read_store.store,
            move |session_id| Ok((session_id == "fixture-session").then(|| fixture_session.clone())),
            |_| Ok(None),
        );
        let response = router
            .oneshot(request("GET", uri, "localhost", None))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response).await,
            (
                expected_status,
                expected_content_type.map(str::to_owned),
                expected_body.to_owned(),
            )
        );
    }

    #[rstest]
    #[tokio::test]
    async fn background_task_output_stream_closes_on_graceful_shutdown_signal(
        fixture_session: Session,
        isolated_read_store: IsolatedReadStore,
    ) {
        let mut fixture_session = fixture_session;
        fixture_session.engine = Engine::Codex;
        fixture_session.transcript_path = None;
        let directory = tempfile::tempdir().unwrap();
        let output_path = directory.path().join("output.log");
        std::fs::write(&output_path, "initial output").unwrap();
        let (_restart_sender, restart_signal) = watch::channel(false);
        let (shutdown_sender, shutdown_signal) = watch::channel(false);
        let loaders = RouteLoaders::new_with_background_task_output_event_stream(
            |_| Ok(Vec::new()),
            |_| Ok(Vec::new()),
            |_, _| Ok(()),
            |_| Ok(Vec::new()),
            |_| Ok(Box::pin(stream::pending())),
        )
        .with_background_task_loader({
            let output_path = output_path.clone();
            move |session_id| {
                Ok((session_id == "fixture-session")
                    .then(|| BackgroundTask {
                        id: "fixture-background-task-id".to_owned(),
                        description: "Background command".to_owned(),
                        elapsed_seconds: 1,
                        kind: BackgroundTaskKind::BackgroundTask,
                        output_path: Some(output_path.clone()),
                        agent_type: None,
                    })
                    .into_iter()
                    .collect())
            }
        });
        let router = app_with_assets_and_queued_prompt_loaders_and_restart_signal(
            &TEST_DIST,
            isolated_read_store.store,
            move |session_id| Ok((session_id == "fixture-session").then(|| fixture_session.clone())),
            |_| Ok(None),
            loaders,
            restart_signal,
            SessionStoreWatch {
                events: tokio::sync::broadcast::channel(1).1,
                available: false,
                sessions_dir: None,
            },
            shutdown_signal,
            None,
            super::actions::SessionActionLocks::default(),
            super::actions::CommandRuns::default(),
        );
        let response = router
            .oneshot(request(
                "GET",
                "/api/sessions/fixture-session/background-tasks/fixture-background-task-id/output/events",
                "localhost",
                None,
            ))
            .await
            .unwrap();
        let mut body = response.into_body().into_data_stream();
        let initial_event = body.next().await.unwrap().unwrap().to_vec();

        shutdown_sender.send_replace(true);
        let after_shutdown = tokio::time::timeout(std::time::Duration::from_secs(1), body.next())
            .await
            .map(|chunk| {
                chunk.map(|chunk| {
                    chunk
                        .map(|bytes| bytes.to_vec())
                        .map_err(|error| error.to_string())
                })
            })
            .map_err(|_| "shutdown timed out");

        assert_eq!(
            (initial_event, after_shutdown),
            (
                indoc! {"
                    data: {\"output\":\"initial output\"}

                "}
                .as_bytes()
                .to_vec(),
                Ok(None),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn api_responses_are_gzip_encoded(
        fixture_session: Session,
        isolated_read_store: IsolatedReadStore,
    ) {
        let router = app_with_assets_and_loader(
            &TEST_DIST,
            isolated_read_store.store,
            move |session_id| Ok((session_id == "fixture-session").then(|| fixture_session.clone())),
            |_| Ok(None),
        );

        let compressed_api = router
            .oneshot(compressed_request("/api/sessions/fixture-session/messages"))
            .await
            .unwrap();
        let compressed_api_encoding = compressed_api
            .headers()
            .get(CONTENT_ENCODING)
            .map(|value| value.to_str().unwrap().to_owned());
        let compressed_api_body = to_bytes(compressed_api.into_body(), usize::MAX)
            .await
            .unwrap();

        assert_eq!(
            (
                compressed_api_encoding,
                decode_gzip(&compressed_api_body),
            ),
            (
                Some("gzip".to_owned()),
                br#"{"messages":[],"backgroundTasks":[],"start":0,"total":0,"hasUnansweredProposal":false,"activeQuestionIndex":null}"#.to_vec(),
            ),
        );
    }

    #[rstest]
    #[case::javascript("/assets/app-abcdef12.js", "text/javascript", include_bytes!("watch_web/test_assets/assets/app-abcdef12.js").as_slice())]
    #[case::stylesheet("/assets/app-abcdef12.css", "text/css", include_bytes!("watch_web/test_assets/assets/app-abcdef12.css").as_slice())]
    #[case::index("/", "text/html", include_bytes!("watch_web/test_assets/index.html").as_slice())]
    #[case::spa_fallback("/sessions/fixture-session", "text/html", include_bytes!("watch_web/test_assets/index.html").as_slice())]
    #[tokio::test]
    async fn static_responses_are_gzip_encoded(
        #[case] uri: &str,
        #[case] expected_content_type: &str,
        #[case] expected_body: &[u8],
        isolated_read_store: IsolatedReadStore,
    ) {
        let response = app_with_assets(&TEST_DIST, isolated_read_store.store)
            .oneshot(compressed_request(uri))
            .await
            .unwrap();
        let status = response.status();
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .map(|value| value.to_str().unwrap().to_owned());
        let content_encoding = response
            .headers()
            .get(CONTENT_ENCODING)
            .map(|value| value.to_str().unwrap().to_owned());
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();

        assert_eq!(
            (status, content_type, content_encoding, decode_gzip(&body),),
            (
                StatusCode::OK,
                Some(expected_content_type.to_owned()),
                Some("gzip".to_owned()),
                expected_body.to_vec(),
            ),
        );
    }

    #[rstest]
    #[case::hashed_javascript("/assets/app-abcdef12.js", "public, max-age=31536000, immutable")]
    #[case::hash_contains_hyphen("/assets/app-Ab-d_f12.js", "public, max-age=31536000, immutable")]
    #[case::hashed_stylesheet("/assets/app-abcdef12.css", "public, max-age=31536000, immutable")]
    #[case::unhashed_stylesheet("/assets/app.css", "no-cache")]
    #[case::descriptive_suffix_is_not_a_hash("/assets/logo-illustration.svg", "no-cache")]
    #[case::index_root("/", "no-cache")]
    #[case::direct_index("/index.html", "no-cache")]
    #[case::spa_fallback("/sessions/fixture-session", "no-cache")]
    #[tokio::test]
    async fn static_cache_policy_matches_asset_hashing(
        #[case] uri: &str,
        #[case] expected_cache_control: &str,
        isolated_read_store: IsolatedReadStore,
    ) {
        let response = app_with_assets(&TEST_DIST, isolated_read_store.store)
            .oneshot(request("GET", uri, "localhost", None))
            .await
            .unwrap();
        let cache_control = response
            .headers()
            .get(CACHE_CONTROL)
            .map(|value| value.to_str().unwrap().to_owned());

        assert_eq!(cache_control, Some(expected_cache_control.to_owned()));
    }

    #[tokio::test]
    async fn compression_layer_sends_sse_events_without_compression() {
        let router = axum::Router::new()
            .route(
                "/api/events",
                axum::routing::get(|| async {
                    Sse::new(
                        stream::once(async {
                            Ok::<_, std::convert::Infallible>(
                                Event::default().data("ready".repeat(32)),
                            )
                        })
                        .chain(stream::pending()),
                    )
                }),
            )
            .layer(compression_layer());
        let response = router
            .oneshot(compressed_request("/api/events"))
            .await
            .unwrap();
        let status = response.status();
        let content_encoding = response
            .headers()
            .get(CONTENT_ENCODING)
            .map(|value| value.to_str().unwrap().to_owned());
        let first_chunk = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            response.into_body().into_data_stream().next(),
        )
        .await
        .unwrap()
        .unwrap()
        .unwrap();
        let expected_event = format!(
            indoc! {"
                data: {}

            "},
            "ready".repeat(32),
        );

        assert_eq!(
            (
                status,
                content_encoding,
                String::from_utf8(first_chunk.to_vec()).unwrap(),
            ),
            (StatusCode::OK, None, expected_event),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn matching_origin_reaches_the_action_route(isolated_read_store: IsolatedReadStore) {
        let response = app(
            isolated_read_store.store,
            watch::channel(false).1,
            SessionStoreWatch {
                events: tokio::sync::broadcast::channel(1).1,
                available: true,
                sessions_dir: None,
            },
            watch::channel(false).1,
            None,
            super::actions::SessionActionLocks::default(),
            super::actions::CommandRuns::default(),
        )
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/sessions/not-found/answer")
                .header(HOST, "localhost")
                .header(ORIGIN, "http://localhost")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"skip":"invalid"}"#))
                .unwrap(),
        )
        .await
        .unwrap();

        assert_eq!(
            response_snapshot(response).await,
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("text/plain; charset=utf-8".to_owned()),
                "Failed to deserialize the JSON body into the target type: skip: invalid type: string \"invalid\", expected a boolean at line 1 column 17".to_owned(),
            )
        );
    }
    fn request(method: &str, uri: &str, host: &str, origin: Option<&str>) -> Request<Body> {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header(HOST, host);
        if let Some(origin) = origin {
            builder = builder.header(ORIGIN, origin);
        }
        builder.body(Body::empty()).unwrap()
    }

    fn compressed_request(uri: &str) -> Request<Body> {
        Request::builder()
            .method("GET")
            .uri(uri)
            .header(HOST, "localhost")
            .header("accept-encoding", "gzip")
            .body(Body::empty())
            .unwrap()
    }

    fn decode_gzip(body: &[u8]) -> Vec<u8> {
        let mut decoder = GzDecoder::new(body);
        let mut decoded = Vec::new();
        decoder.read_to_end(&mut decoded).unwrap();
        decoded
    }

    async fn response_snapshot(response: Response<Body>) -> (StatusCode, Option<String>, String) {
        let status = response.status();
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .map(|value| value.to_str().unwrap().to_owned());
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (
            status,
            content_type,
            String::from_utf8(body.to_vec()).unwrap(),
        )
    }
}
