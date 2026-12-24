use std::sync::Arc;

use tokio::sync::{Notify, watch};

/// Tells the connected screens to refetch. Every receiver is one connected screen.
#[derive(Clone)]
pub(in crate::commands::agent) struct EnrichmentUpdates {
    sender: watch::Sender<()>,
    connections: Arc<Notify>,
}

impl EnrichmentUpdates {
    pub(super) fn new() -> Self {
        let (sender, _) = watch::channel(());
        Self {
            sender,
            connections: Arc::default(),
        }
    }

    pub(in crate::commands::agent) fn subscribe(&self) -> watch::Receiver<()> {
        let receiver = self.sender.subscribe();
        self.connections.notify_one();
        receiver
    }

    pub(in crate::commands::agent) fn notify(&self) {
        self.sender.send_replace(());
    }

    pub(super) fn is_watched(&self) -> bool {
        self.sender.receiver_count() > 0
    }

    /// Completes when a screen has connected since the last call.
    pub(super) async fn connected(&self) {
        self.connections.notified().await;
    }
}
