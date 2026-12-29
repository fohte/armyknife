use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::response::sse::Event;
use tokio::sync::{broadcast, watch};
use tokio::time::{self, Instant};

use crate::commands::agent::store;
use crate::commands::agent::types::{Engine, Session};
use crate::commands::agent::usage::codex;
use crate::commands::agent::usage::model::{EngineQuota, EngineQuotas, UsageResponse};
use crate::commands::agent::watch_web::cliproxyapi;

pub(super) trait UsageSource: Clone + Send + Sync + 'static {
    fn load(
        &self,
        rescan_codex_rollouts: bool,
    ) -> impl Future<Output = anyhow::Result<UsageResponse>> + Send;
}

#[derive(Clone)]
pub(super) struct LiveUsageSource {
    store: store::WatchWebReadStore,
    transcript_cache: Arc<Mutex<codex::TranscriptCache>>,
    codex_home: Option<PathBuf>,
    codex_quota_cache: Arc<Mutex<CodexQuotaCache>>,
    cliproxyapi_source: cliproxyapi::Source,
}

impl LiveUsageSource {
    pub(super) fn new(store: store::WatchWebReadStore) -> Self {
        let codex_home = crate::shared::dirs::codex_home_dir();
        Self {
            store,
            transcript_cache: Arc::default(),
            codex_home,
            codex_quota_cache: Arc::new(Mutex::new(CodexQuotaCache::default())),
            cliproxyapi_source: cliproxyapi::Source::from_env(),
        }
    }
}

impl UsageSource for LiveUsageSource {
    async fn load(&self, rescan_codex_rollouts: bool) -> anyhow::Result<UsageResponse> {
        let store = self.store.clone();
        let transcript_cache = Arc::clone(&self.transcript_cache);
        let codex_home = self.codex_home.clone();
        let codex_quota_cache = Arc::clone(&self.codex_quota_cache);
        let local_usage = tokio::task::spawn_blocking(move || {
            load_usage_response(
                &store,
                &transcript_cache,
                codex_home.as_deref(),
                &codex_quota_cache,
                rescan_codex_rollouts,
            )
        });
        let (local_usage, cli_proxy_api) =
            tokio::join!(local_usage, self.cliproxyapi_source.load());
        let mut usage = local_usage??;
        usage.cli_proxy_api = cli_proxy_api;
        Ok(usage)
    }
}

const USAGE_REFRESH_DEBOUNCE: Duration = Duration::from_millis(150);
const USAGE_MIN_REFRESH_INTERVAL: Duration = Duration::from_secs(1);

pub(super) type UsageSnapshot = Result<UsageResponse, String>;

#[derive(Clone)]
pub(super) struct UsageMonitor {
    inner: Arc<UsageMonitorInner>,
}

struct UsageMonitorInner {
    updates: watch::Sender<Option<UsageSnapshot>>,
    subscribers: watch::Sender<usize>,
    codex_rollout_scan_requested: Arc<AtomicBool>,
}

pub(super) struct UsageSubscription {
    pub(super) updates: watch::Receiver<Option<UsageSnapshot>>,
    pub(super) _guard: UsageSubscriberGuard,
}

pub(super) fn usage_event(snapshot: UsageSnapshot) -> Event {
    match snapshot {
        Ok(usage) => Event::default()
            .event("usage")
            .json_data(usage)
            .unwrap_or_else(|_| {
                Event::default()
                    .event("usage-error")
                    .data("serialization failed")
            }),
        Err(error) => Event::default().event("usage-error").data(error),
    }
}

pub(super) struct UsageSubscriberGuard {
    subscribers: watch::Sender<usize>,
}

impl Drop for UsageSubscriberGuard {
    fn drop(&mut self) {
        self.subscribers
            .send_modify(|count| *count = count.saturating_sub(1));
    }
}

impl UsageMonitor {
    pub(super) fn new<S: UsageSource>(source: S, store_events: broadcast::Receiver<()>) -> Self {
        let (updates, _) = watch::channel(None);
        let (subscribers, subscriber_receiver) = watch::channel(0);
        let codex_rollout_scan_requested = Arc::new(AtomicBool::new(true));
        tokio::spawn(run_usage_monitor(
            source,
            subscriber_receiver,
            updates.clone(),
            store_events,
            Arc::clone(&codex_rollout_scan_requested),
        ));
        Self {
            inner: Arc::new(UsageMonitorInner {
                updates,
                subscribers,
                codex_rollout_scan_requested,
            }),
        }
    }

    pub(super) fn subscribe(&self) -> UsageSubscription {
        self.inner.subscribers.send_modify(|count| {
            if *count == 0 {
                // Force a fresh read when a client reconnects after all subscribers leave.
                self.inner.updates.send_replace(None);
                self.inner
                    .codex_rollout_scan_requested
                    .store(true, Ordering::Release);
            }
            *count = count.saturating_add(1);
        });
        UsageSubscription {
            updates: self.inner.updates.subscribe(),
            _guard: UsageSubscriberGuard {
                subscribers: self.inner.subscribers.clone(),
            },
        }
    }
}

async fn run_usage_monitor<S: UsageSource>(
    source: S,
    mut subscriber_receiver: watch::Receiver<usize>,
    updates: watch::Sender<Option<UsageSnapshot>>,
    mut store_events: broadcast::Receiver<()>,
    codex_rollout_scan_requested: Arc<AtomicBool>,
) {
    let mut event_channel_open = true;
    loop {
        while *subscriber_receiver.borrow_and_update() == 0 {
            if event_channel_open {
                tokio::select! {
                    changed = subscriber_receiver.changed() => {
                        if changed.is_err() {
                            return;
                        }
                    }
                    signal = store_events.recv() => {
                        if matches!(signal, Err(broadcast::error::RecvError::Closed)) {
                            event_channel_open = false;
                        }
                    }
                }
            } else if subscriber_receiver.changed().await.is_err() {
                return;
            }
        }

        let rescan_codex_rollouts = codex_rollout_scan_requested.swap(false, Ordering::AcqRel);
        refresh_usage(
            &source,
            &subscriber_receiver,
            &updates,
            rescan_codex_rollouts,
        )
        .await;
        let mut last_refresh_at = Instant::now();

        loop {
            if *subscriber_receiver.borrow() == 0 {
                break;
            }
            let has_signal = tokio::select! {
                changed = subscriber_receiver.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    *subscriber_receiver.borrow() > 0
                }
                signal = store_events.recv(), if event_channel_open => {
                    match signal {
                        Ok(()) | Err(broadcast::error::RecvError::Lagged(_)) => true,
                        Err(broadcast::error::RecvError::Closed) => {
                            event_channel_open = false;
                            false
                        }
                    }
                }
            };
            if !has_signal {
                continue;
            }
            if !debounce_store_events(
                &mut subscriber_receiver,
                &mut store_events,
                &mut event_channel_open,
            )
            .await
            {
                break;
            }
            if !wait_for_refresh_interval(
                &mut subscriber_receiver,
                &mut store_events,
                &mut event_channel_open,
                last_refresh_at,
            )
            .await
            {
                break;
            }
            if *subscriber_receiver.borrow() > 0 {
                let rescan_codex_rollouts =
                    codex_rollout_scan_requested.swap(false, Ordering::AcqRel);
                refresh_usage(
                    &source,
                    &subscriber_receiver,
                    &updates,
                    rescan_codex_rollouts,
                )
                .await;
                last_refresh_at = Instant::now();
            }
        }
    }
}

async fn debounce_store_events(
    subscribers: &mut watch::Receiver<usize>,
    store_events: &mut broadcast::Receiver<()>,
    event_channel_open: &mut bool,
) -> bool {
    loop {
        // Store events are coalesced by a one-shot deadline; subscriber changes can wake the select.
        // ast-grep-ignore: no-polling-timer
        tokio::select! {
            () = time::sleep(USAGE_REFRESH_DEBOUNCE) => {
                return *watch::Receiver::<usize>::borrow(subscribers) > 0;
            }
            changed = subscribers.changed() => {
                if changed.is_err() || *watch::Receiver::<usize>::borrow(subscribers) == 0 {
                    return false;
                }
            }
            signal = store_events.recv(), if *event_channel_open => {
                match signal {
                    Ok(()) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => *event_channel_open = false,
                }
            }
        }
    }
}

async fn wait_for_refresh_interval(
    subscribers: &mut watch::Receiver<usize>,
    store_events: &mut broadcast::Receiver<()>,
    event_channel_open: &mut bool,
    last_refresh_at: Instant,
) -> bool {
    let deadline = last_refresh_at + USAGE_MIN_REFRESH_INTERVAL;
    loop {
        // A one-shot deadline enforces refresh spacing while store and subscriber changes wake the select.
        // ast-grep-ignore: no-polling-timer
        tokio::select! {
            () = time::sleep_until(deadline) => {
                return *watch::Receiver::<usize>::borrow(subscribers) > 0;
            }
            changed = subscribers.changed() => {
                if changed.is_err() || *watch::Receiver::<usize>::borrow(subscribers) == 0 {
                    return false;
                }
            }
            signal = store_events.recv(), if *event_channel_open => {
                match signal {
                    Ok(()) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => *event_channel_open = false,
                }
            }
        }
    }
}

async fn refresh_usage<S: UsageSource>(
    source: &S,
    subscribers: &watch::Receiver<usize>,
    updates: &watch::Sender<Option<UsageSnapshot>>,
    rescan_codex_rollouts: bool,
) {
    let snapshot = source.load(rescan_codex_rollouts).await.map_err(|error| {
        tracing::warn!(%error, "failed to load agent usage");
        format!("{error:#}")
    });
    if *watch::Receiver::<usize>::borrow(subscribers) == 0
        || watch::Sender::<Option<UsageSnapshot>>::borrow(updates).as_ref() == Some(&snapshot)
    {
        return;
    }
    updates.send_replace(Some(snapshot));
}

#[cfg(test)]
pub(super) fn no_updates_subscription() -> UsageSubscription {
    let (updates, _) = watch::channel(None);
    let (subscribers, _) = watch::channel(1);
    UsageSubscription {
        updates: updates.subscribe(),
        _guard: UsageSubscriberGuard { subscribers },
    }
}

fn load_usage_response(
    read_store: &store::WatchWebReadStore,
    transcript_cache: &Mutex<codex::TranscriptCache>,
    codex_home: Option<&Path>,
    codex_quota_cache: &Mutex<CodexQuotaCache>,
    rescan_codex_rollouts: bool,
) -> anyhow::Result<UsageResponse> {
    recover_codex_quota_cache(codex_quota_cache).rollout_scan_pending |= rescan_codex_rollouts;
    let sessions = read_store.list_all_sessions()?;
    let stored_usage = read_store.usage_snapshots()?;
    let stored_quotas = read_store.engine_quotas()?;
    let mut codex_quota_cache = recover_codex_quota_cache(codex_quota_cache);
    codex_quota_cache.read_rollouts_if_pending(codex_home, codex::read_latest_quota_from);
    let mut transcript_cache = recover_transcript_cache(transcript_cache);
    Ok(usage_response(
        sessions,
        stored_usage,
        stored_quotas,
        &mut transcript_cache,
        &mut codex_quota_cache,
    ))
}

fn recover_codex_quota_cache(
    codex_quota_cache: &Mutex<CodexQuotaCache>,
) -> MutexGuard<'_, CodexQuotaCache> {
    match codex_quota_cache.lock() {
        Ok(cache) => cache,
        Err(poisoned) => {
            let mut cache = poisoned.into_inner();
            cache.rollout_scan_pending = true;
            codex_quota_cache.clear_poison();
            cache
        }
    }
}

struct CodexQuotaCache {
    quota: Option<EngineQuota>,
    rollout_scan_pending: bool,
}

impl Default for CodexQuotaCache {
    fn default() -> Self {
        Self {
            quota: None,
            rollout_scan_pending: true,
        }
    }
}

impl CodexQuotaCache {
    fn update(&mut self, quota: Option<EngineQuota>) {
        if let Some(quota) = quota
            && self
                .quota
                .as_ref()
                .is_none_or(|current| quota.observed_at > current.observed_at)
        {
            self.quota = Some(quota);
        }
    }

    // Store-linked transcripts cover ordinary updates; reconnects rescan to include external Codex use.
    fn read_rollouts_if_pending(
        &mut self,
        codex_home: Option<&Path>,
        read: impl FnOnce(&Path) -> anyhow::Result<Option<EngineQuota>>,
    ) {
        let Some(codex_home) = codex_home else {
            self.rollout_scan_pending = false;
            return;
        };
        if !self.rollout_scan_pending {
            return;
        }

        match read(codex_home) {
            Ok(quota) => {
                self.update(quota);
                self.rollout_scan_pending = false;
            }
            Err(error) => {
                self.rollout_scan_pending = true;
                tracing::warn!(
                    error = %format!("{error:#}"),
                    "failed to scan Codex rollouts; retrying on next usage refresh"
                );
            }
        }
    }
}

fn recover_transcript_cache(
    transcript_cache: &Mutex<codex::TranscriptCache>,
) -> MutexGuard<'_, codex::TranscriptCache> {
    match transcript_cache.lock() {
        Ok(cache) => cache,
        Err(poisoned) => {
            let mut cache = poisoned.into_inner();
            cache.clear();
            transcript_cache.clear_poison();
            cache
        }
    }
}

fn usage_response<S: Borrow<Session>>(
    sessions: Vec<S>,
    stored_usage: Vec<crate::commands::agent::usage::model::SessionUsage>,
    stored_quotas: Vec<EngineQuota>,
    transcript_cache: &mut codex::TranscriptCache,
    codex_quota_cache: &mut CodexQuotaCache,
) -> UsageResponse {
    let transcript_paths = sessions
        .iter()
        .filter(|session| <S as Borrow<Session>>::borrow(*session).engine == Engine::Codex)
        .filter_map(|session| {
            <S as Borrow<Session>>::borrow(session)
                .transcript_path
                .clone()
        })
        .collect::<HashSet<_>>();
    transcript_cache.retain(&transcript_paths);

    let mut usage_by_session = stored_usage
        .into_iter()
        .map(|usage| (usage.session_id.clone(), usage))
        .collect::<HashMap<_, _>>();
    let mut response_sessions = Vec::new();
    let mut quotas = EngineQuotas::default();
    for quota in &stored_quotas {
        if quota.engine == Engine::Codex {
            codex_quota_cache.update(Some(quota.clone()));
        }
    }
    for quota in stored_quotas {
        quotas.set(quota);
    }

    for session in sessions {
        let session = <S as Borrow<Session>>::borrow(&session);
        let usage = match session.engine {
            Engine::Claude => usage_by_session.remove(&session.session_id),
            Engine::Codex => session.transcript_path.as_deref().and_then(|path| {
                let (usage, quota) = transcript_cache.read_transcript(path, &session.session_id);
                codex_quota_cache.update(quota);
                usage
            }),
        };
        let Some(usage) = usage else {
            continue;
        };
        response_sessions.push(usage);
    }

    if let Some(quota) = codex_quota_cache.quota.clone()
        && quotas
            .codex
            .as_ref()
            .is_none_or(|current| quota.observed_at > current.observed_at)
    {
        quotas.set(quota);
    }

    response_sessions.sort_by(|left, right| left.session_id.cmp(&right.session_id));
    UsageResponse {
        sessions: response_sessions,
        quotas,
        cli_proxy_api: None,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use indoc::indoc;
    use tokio::sync::broadcast;

    use super::{
        CodexQuotaCache, UsageMonitor, UsageSource, recover_transcript_cache, usage_response,
    };
    use crate::commands::agent::types::Engine;
    use crate::commands::agent::types::{Session, SessionStatus};
    use crate::commands::agent::usage::codex;
    use crate::commands::agent::usage::model::{
        ContextUsage, EngineQuota, EngineQuotas, RateLimitWindow, RateLimits, SessionUsage,
        UsageResponse,
    };

    #[derive(Clone)]
    struct RecordingUsageSource(tokio::sync::mpsc::UnboundedSender<bool>);

    impl UsageSource for RecordingUsageSource {
        async fn load(&self, rescan_codex_rollouts: bool) -> anyhow::Result<UsageResponse> {
            self.0
                .send(rescan_codex_rollouts)
                .expect("test should receive usage source calls");
            Ok(UsageResponse {
                sessions: Vec::new(),
                quotas: EngineQuotas::default(),
                cli_proxy_api: None,
            })
        }
    }

    #[test]
    fn retries_a_failed_rollout_scan_on_the_next_update() {
        let mut attempts = 0;
        let mut cache = CodexQuotaCache::default();
        cache.read_rollouts_if_pending(Some(Path::new("/fixture-codex-home")), |_| {
            attempts += 1;
            anyhow::bail!("fixture scan failure");
        });
        let pending_after_failure = cache.rollout_scan_pending;
        let quota = EngineQuota {
            engine: Engine::Codex,
            rate_limits: RateLimits::default(),
            observed_at: chrono::DateTime::parse_from_rfc3339("2026-11-16T12:00:00Z")
                .unwrap()
                .to_utc(),
        };
        cache.read_rollouts_if_pending(Some(Path::new("/fixture-codex-home")), |_| {
            attempts += 1;
            Ok(Some(quota.clone()))
        });

        assert_eq!(
            (
                attempts,
                pending_after_failure,
                cache.rollout_scan_pending,
                cache.quota,
            ),
            (2, true, false, Some(quota),),
        );
    }

    #[tokio::test(start_paused = true)]
    async fn rescans_rollouts_on_first_connection_and_reconnection() {
        let (load_sender, mut load_receiver) = tokio::sync::mpsc::unbounded_channel();
        let (event_sender, event_receiver) = broadcast::channel(1);
        let monitor = UsageMonitor::new(RecordingUsageSource(load_sender), event_receiver);
        let mut first = monitor.subscribe();
        let first_load = load_receiver
            .recv()
            .await
            .expect("first usage load should start");
        while first.updates.borrow().is_none() {
            first
                .updates
                .changed()
                .await
                .expect("usage monitor should remain open");
        }
        event_sender
            .send(())
            .expect("usage event receiver should remain open");
        let regular_update = tokio::time::timeout(Duration::from_secs(3), load_receiver.recv())
            .await
            .expect("store event should trigger a usage refresh")
            .expect("regular usage load should start");
        drop(first);

        let mut reconnected = monitor.subscribe();
        let reconnect_load = tokio::time::timeout(Duration::from_secs(3), load_receiver.recv())
            .await
            .expect("reconnection should trigger a usage refresh")
            .expect("reconnect usage load should start");
        while reconnected.updates.borrow().is_none() {
            reconnected
                .updates
                .changed()
                .await
                .expect("usage monitor should remain open");
        }

        assert_eq!(
            (first_load, regular_update, reconnect_load),
            (true, false, true),
        );
    }

    #[test]
    fn recovers_a_poisoned_transcript_cache() {
        let directory = tempfile::tempdir().expect("temporary directory should be created");
        let transcript = directory.path().join("fixture-rollout.jsonl");
        std::fs::write(
            &transcript,
            indoc! {r#"
                {"type":"turn_context","payload":{"model":"model-one","effort":"high"}}
                {"type":"event_msg","timestamp":"2026-11-16T12:00:00Z","payload":{"type":"token_count"}}
            "#},
        )
        .expect("fixture rollout should be written");
        let cache = Arc::new(Mutex::new(codex::TranscriptCache::default()));
        let _ = cache
            .lock()
            .expect("transcript cache should lock")
            .read_transcript(&transcript, "fixture-session");

        std::fs::write(
            &transcript,
            indoc! {r#"
                {"type":"turn_context","payload":{"model":"model-two","effort":"high"}}
                {"type":"event_msg","timestamp":"2026-11-16T12:00:00Z","payload":{"type":"token_count"}}
            "#},
        )
        .expect("fixture rollout should be rewritten at the same length");
        let poison_cache = Arc::clone(&cache);
        let panic_result = std::thread::spawn(move || {
            let _guard = poison_cache
                .lock()
                .expect("transcript cache should lock before poisoning");
            panic!("poison the transcript cache for this test");
        })
        .join();
        let was_poisoned = cache.is_poisoned();
        let mut recovered = recover_transcript_cache(&cache);
        let actual = recovered.read_transcript(&transcript, "fixture-session").0;

        assert_eq!(
            (
                panic_result.is_err(),
                was_poisoned,
                cache.is_poisoned(),
                actual,
            ),
            (
                true,
                true,
                false,
                Some(SessionUsage {
                    session_id: "fixture-session".to_owned(),
                    engine: Engine::Codex,
                    model: Some("model-two".to_owned()),
                    effort: Some("high".to_owned()),
                    context: None,
                    rate_limits: RateLimits::default(),
                    version: None,
                    observed_at: chrono::DateTime::parse_from_rfc3339("2026-11-16T12:00:00Z")
                        .unwrap()
                        .to_utc(),
                }),
            ),
        );
    }

    fn codex_session(session_id: &str, transcript_path: PathBuf) -> Session {
        Session {
            launch_id: None,
            session_id: session_id.to_owned(),
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/workspace/fixture-project"),
            transcript_path: Some(transcript_path),
            tty: None,
            tmux_info: None,
            status: SessionStatus::Running,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: chrono::DateTime::parse_from_rfc3339("2026-11-16T11:00:00Z")
                .unwrap()
                .to_utc(),
            updated_at: chrono::DateTime::parse_from_rfc3339("2026-11-16T11:00:00Z")
                .unwrap()
                .to_utc(),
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
            engine: Engine::Codex,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    #[test]
    fn includes_codex_transcript_usage_and_quota_in_response() {
        let directory = tempfile::tempdir().expect("temporary directory should be created");
        let transcript_path = directory
            .path()
            .join("sessions/2026/11/16/rollout-fixture.jsonl");
        std::fs::create_dir_all(
            transcript_path
                .parent()
                .expect("fixture rollout should have a parent directory"),
        )
        .expect("fixture rollout directory should be created");
        std::fs::write(
            &transcript_path,
            indoc! {r#"
                {"type":"turn_context","payload":{"model":"fixture-model-cobalt","effort":"high"}}
                {"type":"session_meta","payload":{"cli_version":"0.99.0"}}
                {"type":"event_msg","timestamp":"2026-11-16T12:00:00Z","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":500,"total_tokens":520},"model_context_window":1000},"rate_limits":{"primary":{"used_percent":31,"window_minutes":300,"resets_at":1794841200},"secondary":{"used_percent":16,"window_minutes":10080,"resets_at":1795435200}}}}
            "#},
        )
        .expect("fixture rollout should be written");
        let mut codex_quota_cache = CodexQuotaCache::default();

        assert_eq!(
            usage_response(
                vec![codex_session("fixture-session", transcript_path)],
                Vec::new(),
                Vec::new(),
                &mut codex::TranscriptCache::default(),
                &mut codex_quota_cache,
            ),
            UsageResponse {
                sessions: vec![SessionUsage {
                    session_id: "fixture-session".to_owned(),
                    engine: Engine::Codex,
                    model: Some("fixture-model-cobalt".to_owned()),
                    effort: Some("high".to_owned()),
                    context: Some(ContextUsage {
                        used_tokens: 520,
                        window_tokens: 1000,
                        used_percentage: 52,
                    }),
                    rate_limits: RateLimits {
                        five_hour: Some(RateLimitWindow {
                            used_percentage: 31.0,
                            resets_at: Some(1794841200),
                            window_seconds: 18_000,
                        }),
                        seven_day: Some(RateLimitWindow {
                            used_percentage: 16.0,
                            resets_at: Some(1795435200),
                            window_seconds: 604_800,
                        }),
                    },
                    version: Some("0.99.0".to_owned()),
                    observed_at: chrono::DateTime::parse_from_rfc3339("2026-11-16T12:00:00Z")
                        .unwrap()
                        .to_utc(),
                }],
                quotas: EngineQuotas {
                    claude: None,
                    codex: Some(EngineQuota {
                        engine: Engine::Codex,
                        rate_limits: RateLimits {
                            five_hour: Some(RateLimitWindow {
                                used_percentage: 31.0,
                                resets_at: Some(1794841200),
                                window_seconds: 18_000,
                            }),
                            seven_day: Some(RateLimitWindow {
                                used_percentage: 16.0,
                                resets_at: Some(1795435200),
                                window_seconds: 604_800,
                            }),
                        },
                        observed_at: chrono::DateTime::parse_from_rfc3339("2026-11-16T12:00:00Z",)
                            .unwrap()
                            .to_utc(),
                    }),
                },
                cli_proxy_api: None,
            },
        );
    }

    #[test]
    fn returns_codex_quota_without_a_visible_session() {
        let directory = tempfile::tempdir().expect("temporary Codex home should exist");
        let earlier_transcript_path = directory
            .path()
            .join("sessions/2026/11/16/rollout-earlier.jsonl");
        std::fs::create_dir_all(
            earlier_transcript_path
                .parent()
                .expect("fixture rollout should have a parent directory"),
        )
        .expect("fixture sessions directory should be created");
        std::fs::write(
            &earlier_transcript_path,
            indoc! {r#"
                {"type":"event_msg","timestamp":"2026-11-16T11:00:00Z","payload":{"type":"token_count","info":null,"rate_limits":{"primary":{"used_percent":8,"window_minutes":300,"resets_at":1794837600},"secondary":{"used_percent":5,"window_minutes":10080,"resets_at":1795431600}}}}
            "#},
        )
        .expect("earlier fixture rollout should be written");
        let transcript_path = directory
            .path()
            .join("archived_sessions/rollout-fixture.jsonl");
        std::fs::create_dir_all(
            transcript_path
                .parent()
                .expect("fixture rollout should have a parent directory"),
        )
        .expect("fixture archive directory should be created");
        std::fs::write(
            &transcript_path,
            indoc! {r#"
                {"type":"event_msg","timestamp":"2026-11-16T12:00:00Z","payload":{"type":"token_count","info":null,"rate_limits":{"primary":{"used_percent":42,"window_minutes":300,"resets_at":1794841200},"secondary":{"used_percent":21,"window_minutes":10080,"resets_at":1795435200}}}}
            "#},
        )
        .expect("archived fixture rollout should be written");
        let codex_quota = codex::read_latest_quota_from(directory.path())
            .expect("archived Codex quota should load");
        let mut codex_quota_cache = CodexQuotaCache::default();
        codex_quota_cache.update(codex_quota);

        assert_eq!(
            usage_response(
                Vec::<Session>::new(),
                Vec::new(),
                Vec::new(),
                &mut codex::TranscriptCache::default(),
                &mut codex_quota_cache,
            ),
            UsageResponse {
                sessions: Vec::new(),
                quotas: EngineQuotas {
                    claude: None,
                    codex: Some(EngineQuota {
                        engine: Engine::Codex,
                        rate_limits: RateLimits {
                            five_hour: Some(RateLimitWindow {
                                used_percentage: 42.0,
                                resets_at: Some(1794841200),
                                window_seconds: 18_000,
                            }),
                            seven_day: Some(RateLimitWindow {
                                used_percentage: 21.0,
                                resets_at: Some(1795435200),
                                window_seconds: 604_800,
                            }),
                        },
                        observed_at: chrono::DateTime::parse_from_rfc3339("2026-11-16T12:00:00Z")
                            .unwrap()
                            .to_utc(),
                    }),
                },
                cli_proxy_api: None,
            },
        );
    }

    #[test]
    fn reads_appended_transcript_quota_without_a_rollout_event() {
        let directory = tempfile::tempdir().expect("temporary directory should be created");
        let transcript_path = directory.path().join("fixture-rollout.jsonl");
        std::fs::write(
            &transcript_path,
            indoc! {r#"
                {"type":"event_msg","timestamp":"2026-11-16T12:00:00Z","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":12,"window_minutes":300,"resets_at":1794841200}}}}
            "#},
        )
        .expect("fixture transcript should be written");
        let sessions = vec![codex_session("fixture-session", transcript_path.clone())];
        let mut transcript_cache = codex::TranscriptCache::default();
        let mut codex_quota_cache = CodexQuotaCache::default();
        let _ = usage_response(
            sessions.clone(),
            Vec::new(),
            Vec::new(),
            &mut transcript_cache,
            &mut codex_quota_cache,
        );
        std::fs::OpenOptions::new()
            .append(true)
            .open(&transcript_path)
            .expect("fixture transcript should open for append")
            .write_all(
                indoc! {r#"
                    {"type":"event_msg","timestamp":"2026-11-16T13:00:00Z","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":44,"window_minutes":300,"resets_at":1794844800}}}}
                    {"type":"event_msg","timestamp":"2026-11-16T14:00:00Z","payload":{"type":"token_count","info":{"last_token_usage":{"total_tokens":50}}}}
                "#}
                .as_bytes(),
            )
            .expect("new transcript records should be appended");

        assert_eq!(
            usage_response(
                sessions,
                Vec::new(),
                Vec::new(),
                &mut transcript_cache,
                &mut codex_quota_cache,
            ),
            UsageResponse {
                sessions: vec![SessionUsage {
                    session_id: "fixture-session".to_owned(),
                    engine: Engine::Codex,
                    model: None,
                    effort: None,
                    context: None,
                    rate_limits: RateLimits {
                        five_hour: Some(RateLimitWindow {
                            used_percentage: 44.0,
                            resets_at: Some(1794844800),
                            window_seconds: 18_000,
                        }),
                        seven_day: None,
                    },
                    version: None,
                    observed_at: chrono::DateTime::parse_from_rfc3339("2026-11-16T14:00:00Z")
                        .unwrap()
                        .to_utc(),
                }],
                quotas: EngineQuotas {
                    claude: None,
                    codex: Some(EngineQuota {
                        engine: Engine::Codex,
                        rate_limits: RateLimits {
                            five_hour: Some(RateLimitWindow {
                                used_percentage: 44.0,
                                resets_at: Some(1794844800),
                                window_seconds: 18_000,
                            }),
                            seven_day: None,
                        },
                        observed_at: chrono::DateTime::parse_from_rfc3339("2026-11-16T13:00:00Z")
                            .unwrap()
                            .to_utc(),
                    }),
                },
                cli_proxy_api: None,
            },
        );
    }

    #[test]
    fn returns_transcript_quota_when_the_rollout_scan_fails() {
        let directory = tempfile::tempdir().expect("temporary directory should be created");
        let transcript_path = directory.path().join("fixture-rollout.jsonl");
        std::fs::write(
            &transcript_path,
            indoc! {r#"
                {"type":"event_msg","timestamp":"2026-11-16T12:00:00Z","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":12,"window_minutes":300,"resets_at":1794841200}}}}
            "#},
        )
        .expect("fixture transcript should be written");
        let mut codex_quota_cache = CodexQuotaCache::default();
        codex_quota_cache.read_rollouts_if_pending(Some(Path::new("/fixture-codex-home")), |_| {
            anyhow::bail!("fixture scan failure")
        });

        assert_eq!(
            usage_response(
                vec![codex_session("fixture-session", transcript_path)],
                Vec::new(),
                Vec::new(),
                &mut codex::TranscriptCache::default(),
                &mut codex_quota_cache,
            ),
            UsageResponse {
                sessions: vec![SessionUsage {
                    session_id: "fixture-session".to_owned(),
                    engine: Engine::Codex,
                    model: None,
                    effort: None,
                    context: None,
                    rate_limits: RateLimits {
                        five_hour: Some(RateLimitWindow {
                            used_percentage: 12.0,
                            resets_at: Some(1794841200),
                            window_seconds: 18_000,
                        }),
                        seven_day: None,
                    },
                    version: None,
                    observed_at: chrono::DateTime::parse_from_rfc3339("2026-11-16T12:00:00Z")
                        .unwrap()
                        .to_utc(),
                }],
                quotas: EngineQuotas {
                    claude: None,
                    codex: Some(EngineQuota {
                        engine: Engine::Codex,
                        rate_limits: RateLimits {
                            five_hour: Some(RateLimitWindow {
                                used_percentage: 12.0,
                                resets_at: Some(1794841200),
                                window_seconds: 18_000,
                            }),
                            seven_day: None,
                        },
                        observed_at: chrono::DateTime::parse_from_rfc3339("2026-11-16T12:00:00Z")
                            .unwrap()
                            .to_utc(),
                    }),
                },
                cli_proxy_api: None,
            },
        );
    }

    #[test]
    fn keeps_the_newest_quota_when_its_session_disappears() {
        let directory = tempfile::tempdir().expect("temporary directory should be created");
        let newest_path = directory.path().join("newest-rollout.jsonl");
        let older_path = directory.path().join("older-rollout.jsonl");
        std::fs::write(
            &newest_path,
            indoc! {r#"
                {"type":"event_msg","timestamp":"2026-11-16T13:00:00Z","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":58,"window_minutes":300,"resets_at":1794844800}}}}
            "#},
        )
        .expect("newest transcript should be written");
        std::fs::write(
            &older_path,
            indoc! {r#"
                {"type":"event_msg","timestamp":"2026-11-16T12:00:00Z","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":10,"window_minutes":300,"resets_at":1794841200}}}}
            "#},
        )
        .expect("older transcript should be written");
        let mut transcript_cache = codex::TranscriptCache::default();
        let mut codex_quota_cache = CodexQuotaCache::default();
        let _ = usage_response(
            vec![codex_session("newest-session", newest_path)],
            Vec::new(),
            Vec::new(),
            &mut transcript_cache,
            &mut codex_quota_cache,
        );

        assert_eq!(
            usage_response(
                vec![codex_session("older-session", older_path)],
                Vec::new(),
                Vec::new(),
                &mut transcript_cache,
                &mut codex_quota_cache,
            ),
            UsageResponse {
                sessions: vec![SessionUsage {
                    session_id: "older-session".to_owned(),
                    engine: Engine::Codex,
                    model: None,
                    effort: None,
                    context: None,
                    rate_limits: RateLimits {
                        five_hour: Some(RateLimitWindow {
                            used_percentage: 10.0,
                            resets_at: Some(1794841200),
                            window_seconds: 18_000,
                        }),
                        seven_day: None,
                    },
                    version: None,
                    observed_at: chrono::DateTime::parse_from_rfc3339("2026-11-16T12:00:00Z")
                        .unwrap()
                        .to_utc(),
                }],
                quotas: EngineQuotas {
                    claude: None,
                    codex: Some(EngineQuota {
                        engine: Engine::Codex,
                        rate_limits: RateLimits {
                            five_hour: Some(RateLimitWindow {
                                used_percentage: 58.0,
                                resets_at: Some(1794844800),
                                window_seconds: 18_000,
                            }),
                            seven_day: None,
                        },
                        observed_at: chrono::DateTime::parse_from_rfc3339("2026-11-16T13:00:00Z")
                            .unwrap()
                            .to_utc(),
                    }),
                },
                cli_proxy_api: None,
            },
        );
    }
}
