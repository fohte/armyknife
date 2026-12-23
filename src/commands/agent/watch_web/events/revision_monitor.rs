use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{broadcast, watch};
use tokio::time;

pub(super) const WATCHER_DEBOUNCE: Duration = Duration::from_millis(150);
const REVISION_RETRY_INITIAL_DELAY: Duration = Duration::from_millis(200);
pub(super) const REVISION_RETRY_MAX_ATTEMPTS: usize = 4;
const REVISION_RETRY_WARNING_INTERVAL: Duration = Duration::from_secs(30);

type RevisionReader = Arc<dyn Fn() -> anyhow::Result<i64> + Send + Sync>;

#[derive(Clone)]
pub(super) struct RevisionMonitor {
    inner: Arc<RevisionMonitorInner>,
}

struct RevisionMonitorInner {
    revisions: watch::Sender<Option<i64>>,
    subscribers: watch::Sender<usize>,
    session_store_watcher_available: watch::Sender<bool>,
}

pub(super) struct RevisionSubscription {
    pub(super) revisions: watch::Receiver<Option<i64>>,
    pub(super) _guard: RevisionSubscriberGuard,
}

pub(super) struct RevisionSubscriberGuard {
    subscribers: watch::Sender<usize>,
}

impl Drop for RevisionSubscriberGuard {
    fn drop(&mut self) {
        self.subscribers
            .send_modify(|count| *count = count.saturating_sub(1));
    }
}

impl RevisionMonitor {
    pub(super) fn new(
        read_revision: impl Fn() -> anyhow::Result<i64> + Send + Sync + 'static,
        session_store_events: broadcast::Receiver<()>,
        session_store_watcher_available: bool,
    ) -> Self {
        let (revisions, _) = watch::channel(None);
        let (subscribers, subscriber_receiver) = watch::channel(0);
        let (session_store_watcher_available, _) = watch::channel(session_store_watcher_available);
        let read_revision: RevisionReader = Arc::new(read_revision);
        tokio::spawn(run_revision_monitor(
            subscriber_receiver,
            revisions.clone(),
            Arc::clone(&read_revision),
            session_store_events,
            session_store_watcher_available.clone(),
        ));
        Self {
            inner: Arc::new(RevisionMonitorInner {
                revisions,
                subscribers,
                session_store_watcher_available,
            }),
        }
    }

    pub(super) fn subscribe(&self) -> RevisionSubscription {
        self.inner.subscribers.send_modify(|count| {
            if *count == 0 || !*self.inner.session_store_watcher_available.borrow() {
                self.inner.revisions.send_replace(None);
            }
            *count = count.saturating_add(1);
        });
        let revisions = self.inner.revisions.subscribe();
        RevisionSubscription {
            revisions,
            _guard: RevisionSubscriberGuard {
                subscribers: self.inner.subscribers.clone(),
            },
        }
    }
}

async fn run_revision_monitor(
    mut subscriber_receiver: watch::Receiver<usize>,
    revision_sender: watch::Sender<Option<i64>>,
    read_revision: RevisionReader,
    mut session_store_events: broadcast::Receiver<()>,
    session_store_watcher_available: watch::Sender<bool>,
) {
    let mut event_channel_open = true;
    let mut last_warning_at = None;
    let mut refresh_pending;
    loop {
        while *subscriber_receiver.borrow_and_update() == 0 {
            if event_channel_open {
                tokio::select! {
                    changed = subscriber_receiver.changed() => {
                        if changed.is_err() {
                            return;
                        }
                    }
                    signal = session_store_events.recv() => {
                        if matches!(signal, Err(broadcast::error::RecvError::Closed)) {
                            event_channel_open = false;
                        }
                    }
                }
            } else if subscriber_receiver.changed().await.is_err() {
                return;
            }
        }

        match publish_revision_with_retries(
            &mut subscriber_receiver,
            &revision_sender,
            &read_revision,
            &mut last_warning_at,
        )
        .await
        {
            PublishRevisionOutcome::Published => refresh_pending = false,
            PublishRevisionOutcome::NoSubscribers => continue,
            PublishRevisionOutcome::RetriesExhausted => refresh_pending = true,
        }

        loop {
            if *subscriber_receiver.borrow() == 0 {
                break;
            }
            // Session-store bursts are debounced; subscriber changes can interrupt this wait.
            // ast-grep-ignore: no-polling-timer
            tokio::select! {
                changed = subscriber_receiver.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    if *subscriber_receiver.borrow() == 0 {
                        break;
                    }
                    if refresh_pending
                        || revision_sender.borrow().is_none()
                        || !*session_store_watcher_available.borrow()
                    {
                        match publish_revision_with_retries(
                            &mut subscriber_receiver,
                            &revision_sender,
                            &read_revision,
                            &mut last_warning_at,
                        )
                        .await
                    {
                            PublishRevisionOutcome::Published => refresh_pending = false,
                            PublishRevisionOutcome::NoSubscribers => break,
                            PublishRevisionOutcome::RetriesExhausted => refresh_pending = true,
                        }
                    }
                }
                signal = session_store_events.recv(), if event_channel_open => {
                    if matches!(signal, Err(broadcast::error::RecvError::Closed)) {
                        event_channel_open = false;
                        session_store_watcher_available.send_replace(false);
                    } else {
                        time::sleep(WATCHER_DEBOUNCE).await;
                        while matches!(
                            session_store_events.try_recv(),
                            Ok(()) | Err(broadcast::error::TryRecvError::Lagged(_))
                        ) {}
                        if *subscriber_receiver.borrow() > 0 {
                            match publish_revision_with_retries(
                                &mut subscriber_receiver,
                                &revision_sender,
                                &read_revision,
                                &mut last_warning_at,
                            )
                            .await
                            {
                                PublishRevisionOutcome::Published => refresh_pending = false,
                                PublishRevisionOutcome::NoSubscribers => break,
                                PublishRevisionOutcome::RetriesExhausted => refresh_pending = true,
                            }
                        }
                    }
                }
            }
        }
    }
}

async fn publish_revision(
    revision_sender: &watch::Sender<Option<i64>>,
    read_revision: &RevisionReader,
) -> anyhow::Result<()> {
    let read_revision = Arc::clone(read_revision);
    let revision = tokio::task::spawn_blocking(move || read_revision()).await??;
    if *revision_sender.borrow() != Some(revision) {
        revision_sender.send_replace(Some(revision));
    }
    Ok(())
}

enum PublishRevisionOutcome {
    Published,
    NoSubscribers,
    RetriesExhausted,
}

async fn publish_revision_with_retries(
    subscriber_receiver: &mut watch::Receiver<usize>,
    revision_sender: &watch::Sender<Option<i64>>,
    read_revision: &RevisionReader,
    last_warning_at: &mut Option<time::Instant>,
) -> PublishRevisionOutcome {
    let mut retry_delay = REVISION_RETRY_INITIAL_DELAY;
    for attempt in 1..=REVISION_RETRY_MAX_ATTEMPTS {
        if *subscriber_receiver.borrow() == 0 {
            return PublishRevisionOutcome::NoSubscribers;
        }
        match publish_revision(revision_sender, read_revision).await {
            Ok(()) => return PublishRevisionOutcome::Published,
            Err(error)
                if last_warning_at
                    .is_none_or(|last| last.elapsed() >= REVISION_RETRY_WARNING_INTERVAL) =>
            {
                tracing::warn!(%error, "failed to read session store revision");
                *last_warning_at = Some(time::Instant::now());
            }
            Err(_) => {}
        }
        if attempt == REVISION_RETRY_MAX_ATTEMPTS {
            return PublishRevisionOutcome::RetriesExhausted;
        }

        // A failed revision read triggers capped backoff; subscriber changes cancel the delay.
        // ast-grep-ignore: no-polling-timer
        let sleep = time::sleep(retry_delay);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                () = &mut sleep => break,
                changed = subscriber_receiver.changed() => {
                    if changed.is_err() || *subscriber_receiver.borrow() == 0 {
                        return PublishRevisionOutcome::NoSubscribers;
                    }
                }
            }
        }
        retry_delay = retry_delay.saturating_mul(2);
    }
    PublishRevisionOutcome::RetriesExhausted
}
