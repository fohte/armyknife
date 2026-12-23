//! GitHub Event Streams subscriptions to the pull requests that idle sessions
//! wait on, one for each pull request. A session waits on one for a pass, which
//! is run when the pull request changes.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use anyhow::Result;
use futures_util::future::join_all;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tracing::Instrument;

use super::Event;
use super::jobs::Pass;
use crate::commands::agent::store;
use crate::infra::github::{GitHubClient, StreamEvent};

struct Watch {
    /// Tells it from the other watches the same pull request has had.
    generation: u64,
    watchers: BTreeSet<(Pass, String)>,
    /// Dropping it ends `task`, which then deletes the subscription.
    cancel: Option<oneshot::Sender<()>>,
    task: JoinHandle<()>,
}

pub(super) struct Subscriptions {
    sessions_dir: PathBuf,
    events: mpsc::UnboundedSender<Event>,
    /// Keyed by pull request URL.
    watches: HashMap<String, Watch>,
    /// That of the newest watch.
    generation: u64,
}

impl Subscriptions {
    pub(super) fn new(sessions_dir: PathBuf, events: mpsc::UnboundedSender<Event>) -> Self {
        Self {
            sessions_dir,
            events,
            watches: HashMap::new(),
            generation: 0,
        }
    }

    /// Has the session wait on the pull request at `url` for `pass`, subscribing
    /// to it unless that is done already.
    pub(super) fn watch(
        &mut self,
        client: &'static GitHubClient,
        pass: Pass,
        session_id: &str,
        url: &str,
    ) {
        let watcher = (pass, session_id.to_string());
        if let Some(watch) = self.watches.get_mut(url)
            && watch.cancel.is_some()
            && !watch.task.is_finished()
        {
            watch.watchers.insert(watcher);
            return;
        }
        // One that failed or is being cancelled is replaced.
        let (mut watchers, previous) = match self.watches.remove(url) {
            Some(watch) => (watch.watchers, Some(watch.task)),
            None => (BTreeSet::new(), None),
        };
        watchers.insert(watcher);
        self.generation += 1;
        let (cancel, cancelled) = oneshot::channel();
        let task = tokio::spawn(
            follow(
                client,
                self.sessions_dir.clone(),
                url.to_string(),
                Event::SubscriptionEnded(url.to_string(), self.generation),
                self.events.clone(),
                previous.filter(|task| !task.is_finished()),
                cancelled,
            )
            .instrument(tracing::Span::current()),
        );
        let watch = Watch {
            generation: self.generation,
            watchers,
            cancel: Some(cancel),
            task,
        };
        self.watches.insert(url.to_string(), watch);
    }

    /// Stops the session waiting for `pass` on the pull requests other than
    /// `kept`, and unsubscribes from those that nothing waits on any more.
    pub(super) fn unwatch_except(&mut self, pass: Pass, session_id: &str, kept: &[String]) {
        let watcher = (pass, session_id.to_string());
        for (url, watch) in &mut self.watches {
            if !kept.contains(url) && watch.watchers.remove(&watcher) && watch.watchers.is_empty() {
                watch.cancel = None;
            }
        }
        // A cancelled one stays until its subscription is deleted, so that
        // `watch` can wait for that.
        self.watches
            .retain(|_, watch| watch.cancel.is_some() || !watch.task.is_finished());
    }

    /// What waits on the pull request at `url`.
    pub(super) fn watchers_of(&self, url: &str) -> Vec<(Pass, String)> {
        self.watches
            .get(url)
            .map_or_else(Vec::new, |watch| watch.watchers.iter().cloned().collect())
    }

    /// Drops the pull request whose subscription GitHub ended, and returns what
    /// waited on it. Does nothing when another watch has replaced the one of
    /// `generation`.
    pub(super) fn end(&mut self, url: &str, generation: u64) -> BTreeSet<(Pass, String)> {
        if self
            .watches
            .get(url)
            .is_none_or(|watch| watch.generation != generation)
        {
            return BTreeSet::new();
        }
        self.watches
            .remove(url)
            .map_or_else(BTreeSet::new, |watch| watch.watchers)
    }
}

/// Deletes the subscriptions an earlier daemon left behind. Run before any is
/// created, as GitHub hands an existing one back for the same pull request.
pub(super) async fn delete_leftovers(
    sessions_dir: &Path,
    client: impl FnOnce() -> Result<&'static GitHubClient>,
) {
    let ids = match store::event_subscription_ids(sessions_dir) {
        Ok(ids) if ids.is_empty() => return,
        Ok(ids) => ids,
        Err(error) => {
            tracing::warn!(
                event = "agent.sweep.subscription_records_read_failed",
                error = %format!("{error:#}"),
            );
            return;
        }
    };
    // Getting the client reads the token, so it waits until there is a use.
    let client = match client() {
        Ok(client) => client,
        Err(error) => {
            tracing::warn!(event = "agent.sweep.github_client_unavailable", error = %error);
            return;
        }
    };
    // Together, so that a GitHub that does not answer holds up the first cycle
    // only as long as one request.
    join_all(ids.iter().map(|id| async move {
        if let Err(error) = client.delete_event_subscription(id).await {
            tracing::warn!(
                event = "agent.sweep.pull_request_unsubscribe_failed",
                subscription = %id,
                error = %format!("{error:#}"),
            );
        }
        // Forgotten even so: what is left behind expires within 24 hours.
        forget(sessions_dir, id);
    }))
    .await;
}

/// Subscribes to the pull request at `url` and reports its changes until
/// `cancel` is dropped or GitHub refuses the stream. Deletes the subscription
/// afterwards unless GitHub has dropped it, in which case `ended` is reported.
async fn follow(
    client: &'static GitHubClient,
    sessions_dir: PathBuf,
    url: String,
    ended: Event,
    events: mpsc::UnboundedSender<Event>,
    previous: Option<JoinHandle<()>>,
    mut cancel: oneshot::Receiver<()>,
) {
    // It may still be deleting its subscription, which GitHub would hand back
    // to this one.
    if let Some(previous) = previous {
        let _ = previous.await;
    }
    let created = tokio::select! {
        biased;
        _ = &mut cancel => return,
        created = client.create_event_subscription(&url) => created,
    };
    let id = match created {
        Ok(id) => id,
        Err(error) => {
            tracing::warn!(
                event = "agent.sweep.pull_request_subscribe_failed",
                pr = %url,
                error = %format!("{error:#}"),
            );
            return;
        }
    };
    tracing::info!(event = "agent.sweep.pull_request_subscribed", pr = %url, subscription = %id);
    if let Err(error) = store::record_event_subscription(&sessions_dir, &id, &url) {
        tracing::warn!(
            event = "agent.sweep.subscription_record_failed",
            subscription = %id,
            error = %format!("{error:#}"),
        );
    }

    if report_changes(client, &id, &url, &events, &mut cancel).await {
        forget(&sessions_dir, &id);
        let _ = events.send(ended);
        return;
    }
    match client.delete_event_subscription(&id).await {
        Ok(()) => forget(&sessions_dir, &id),
        // Stays recorded, for the next daemon to try again.
        Err(error) => tracing::warn!(
            event = "agent.sweep.pull_request_unsubscribe_failed",
            subscription = %id,
            error = %format!("{error:#}"),
        ),
    }
}

/// Reports what the subscription's stream delivers until `cancel` is dropped or
/// GitHub refuses the stream. Returns whether GitHub dropped the subscription,
/// which leaves nothing to delete.
async fn report_changes(
    client: &GitHubClient,
    subscription_id: &str,
    url: &str,
    events: &mpsc::UnboundedSender<Event>,
    cancel: &mut oneshot::Receiver<()>,
) -> bool {
    let mut stream = client.event_stream(subscription_id);
    let mut connected = false;
    loop {
        let next = tokio::select! {
            biased;
            _ = &mut *cancel => return false,
            next = stream.next_event() => next,
        };
        match next {
            // What changed while the stream was down is not replayed, so a
            // connection calls for a look too.
            Ok(StreamEvent::Connected) => connected = true,
            Ok(StreamEvent::Changed) => {}
            Ok(StreamEvent::SubscriptionEnded) => return true,
            Err(error) => {
                tracing::warn!(
                    event = "agent.sweep.pull_request_stream_failed",
                    pr = %url,
                    error = %format!("{error:#}"),
                );
                // One that has served a stream has most likely expired while
                // the stream was down.
                return connected;
            }
        }
        let _ = events.send(Event::CheckPullRequest(url.to_string()));
    }
}

fn forget(sessions_dir: &Path, subscription_id: &str) {
    if let Err(error) = store::forget_event_subscription(sessions_dir, subscription_id) {
        tracing::warn!(
            event = "agent.sweep.subscription_forget_failed",
            subscription = %subscription_id,
            error = %format!("{error:#}"),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use indoc::indoc;
    use rstest::{fixture, rstest};
    use serde_json::json;
    use tempfile::TempDir;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    const PR_URL: &str = "https://github.com/owner/repo/pull/1";

    /// `Subscriptions` on an empty store, and what it reports.
    struct Harness {
        sessions_dir: TempDir,
        received: mpsc::UnboundedReceiver<Event>,
        subscriptions: Subscriptions,
    }

    #[fixture]
    fn harness() -> Harness {
        let sessions_dir = TempDir::new().expect("temp dir");
        let (events, received) = mpsc::unbounded_channel();
        let subscriptions = Subscriptions::new(sessions_dir.path().to_path_buf(), events);
        Harness {
            sessions_dir,
            received,
            subscriptions,
        }
    }

    fn client_for(server: &MockServer) -> &'static GitHubClient {
        Box::leak(Box::new(
            GitHubClient::with_base_url(&server.uri(), "test-token").expect("client"),
        ))
    }

    fn created() -> ResponseTemplate {
        ResponseTemplate::new(201).set_body_json(json!({ "id": "sub_1" }))
    }

    fn sse(body: &str) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_raw(body, "text/event-stream")
    }

    /// Answers subscribing with `subscribe`, the first stream request with
    /// `first_stream` and the ones after it with `later_streams`.
    async fn mock_github(
        subscribe: ResponseTemplate,
        first_stream: ResponseTemplate,
        later_streams: ResponseTemplate,
    ) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/event-subscriptions"))
            .respond_with(subscribe)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .respond_with(first_stream)
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .respond_with(later_streams)
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        server
    }

    /// The requests that subscribe or unsubscribe, in order.
    async fn writes(server: &MockServer) -> Vec<String> {
        server
            .received_requests()
            .await
            .expect("requests are recorded")
            .iter()
            .filter(|request| request.method.as_str() != "GET")
            .map(|request| format!("{} {}", request.method, request.url.path()))
            .collect()
    }

    fn records(sessions_dir: &TempDir) -> Vec<String> {
        store::event_subscription_ids(sessions_dir.path()).expect("read records")
    }

    async fn receive(events: &mut mpsc::UnboundedReceiver<Event>) -> Option<Event> {
        tokio::time::timeout(Duration::from_secs(10), events.recv())
            .await
            .ok()
            .flatten()
    }

    fn check() -> Option<Event> {
        Some(Event::CheckPullRequest(PR_URL.to_string()))
    }

    /// Waits for the task that follows `PR_URL` to end.
    async fn settle(subscriptions: &mut Subscriptions) {
        let watch = subscriptions.watches.get_mut(PR_URL).expect("watch");
        tokio::time::timeout(Duration::from_secs(10), &mut watch.task)
            .await
            .expect("task ends")
            .expect("task completes");
    }

    #[rstest]
    #[tokio::test]
    async fn waits_share_a_subscription_that_is_deleted_with_the_last_of_them(harness: Harness) {
        let Harness {
            sessions_dir,
            mut received,
            mut subscriptions,
        } = harness;
        let server = mock_github(
            created(),
            sse(indoc! {r#"
                event: com.github.pull_request.state.changed.v1
                data: {}

            "#}),
            sse(""),
        )
        .await;
        let client = client_for(&server);

        subscriptions.watch(client, Pass::MergedClose, "fixture-first", PR_URL);
        subscriptions.watch(client, Pass::WaitCheck, "fixture-first", PR_URL);
        let reported = [receive(&mut received).await, receive(&mut received).await];
        let recorded = records(&sessions_dir);
        subscriptions.unwatch_except(Pass::MergedClose, "fixture-first", &[]);
        subscriptions.unwatch_except(Pass::WaitCheck, "fixture-first", &[PR_URL.to_string()]);
        let waiting = subscriptions.watchers_of(PR_URL);
        subscriptions.unwatch_except(Pass::WaitCheck, "fixture-first", &[]);
        settle(&mut subscriptions).await;

        assert_eq!(
            (
                reported,
                recorded,
                waiting,
                writes(&server).await,
                records(&sessions_dir),
            ),
            (
                [check(), check()],
                vec!["sub_1".to_string()],
                vec![(Pass::WaitCheck, "fixture-first".to_string())],
                vec![
                    "POST /event-subscriptions".to_string(),
                    "DELETE /event-subscriptions/sub_1".to_string(),
                ],
                Vec::<String>::new(),
            ),
        );
    }

    #[rstest]
    #[case::announced_on_the_stream(
        sse(indoc! {r#"
            event: github.stream.end
            data: {"outcome":"subscription_ended"}

        "#})
    )]
    // As after the machine slept past the expiry.
    #[case::gone_on_reconnect(sse(""))]
    #[tokio::test]
    async fn reports_a_subscription_that_github_dropped(
        harness: Harness,
        #[case] first_stream: ResponseTemplate,
    ) {
        let Harness {
            sessions_dir,
            mut received,
            mut subscriptions,
        } = harness;
        let server = mock_github(created(), first_stream, ResponseTemplate::new(404)).await;

        subscriptions.watch(
            client_for(&server),
            Pass::MergedClose,
            "fixture-first",
            PR_URL,
        );
        let reported = [receive(&mut received).await, receive(&mut received).await];
        settle(&mut subscriptions).await;

        assert_eq!(
            (reported, writes(&server).await, records(&sessions_dir)),
            (
                [
                    check(),
                    Some(Event::SubscriptionEnded(PR_URL.to_string(), 1))
                ],
                vec!["POST /event-subscriptions".to_string()],
                Vec::<String>::new(),
            ),
        );
    }

    #[rstest]
    // The status GitHub answers with at the limit of subscriptions.
    #[case::subscription(
        ResponseTemplate::new(422),
        sse(""),
        &["POST /event-subscriptions", "POST /event-subscriptions"]
    )]
    #[case::stream(
        created(),
        ResponseTemplate::new(403),
        &[
            "POST /event-subscriptions",
            "DELETE /event-subscriptions/sub_1",
            "POST /event-subscriptions",
            "DELETE /event-subscriptions/sub_1",
        ]
    )]
    #[tokio::test]
    async fn refusal_is_retried_only_when_the_session_is_watched_again(
        harness: Harness,
        #[case] subscribe: ResponseTemplate,
        #[case] stream: ResponseTemplate,
        #[case] expected: &[&str],
    ) {
        let Harness {
            mut received,
            mut subscriptions,
            ..
        } = harness;
        let server = mock_github(subscribe, stream.clone(), stream).await;
        let client = client_for(&server);

        for _ in 0..2 {
            subscriptions.watch(client, Pass::MergedClose, "fixture-first", PR_URL);
            settle(&mut subscriptions).await;
        }

        let expected: Vec<_> = expected.iter().map(ToString::to_string).collect();
        assert_eq!(
            (writes(&server).await, received.try_recv().ok()),
            (expected, None),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn watching_again_after_a_refusal_keeps_the_sessions_already_waiting(harness: Harness) {
        let Harness {
            mut subscriptions, ..
        } = harness;
        let server = mock_github(ResponseTemplate::new(422), sse(""), sse("")).await;
        let client = client_for(&server);
        subscriptions.watch(client, Pass::MergedClose, "fixture-first", PR_URL);
        settle(&mut subscriptions).await;

        subscriptions.watch(client, Pass::MergedClose, "fixture-second", PR_URL);

        assert_eq!(
            subscriptions.watchers_of(PR_URL),
            vec![
                (Pass::MergedClose, "fixture-first".to_string()),
                (Pass::MergedClose, "fixture-second".to_string()),
            ],
        );
    }

    #[rstest]
    #[tokio::test]
    async fn keeps_the_record_of_a_subscription_it_could_not_delete(harness: Harness) {
        let Harness {
            sessions_dir,
            mut received,
            mut subscriptions,
        } = harness;
        let server = mock_github(created(), sse(""), sse("")).await;
        Mock::given(method("DELETE"))
            .respond_with(ResponseTemplate::new(500))
            .with_priority(1)
            .mount(&server)
            .await;
        subscriptions.watch(
            client_for(&server),
            Pass::MergedClose,
            "fixture-first",
            PR_URL,
        );
        receive(&mut received).await;

        subscriptions.unwatch_except(Pass::MergedClose, "fixture-first", &[]);
        settle(&mut subscriptions).await;

        assert_eq!(records(&sessions_dir), vec!["sub_1".to_string()]);
    }

    #[rstest]
    #[tokio::test]
    async fn resubscribing_waits_for_the_previous_subscription_to_be_deleted(harness: Harness) {
        let Harness {
            sessions_dir,
            mut received,
            mut subscriptions,
        } = harness;
        let server = mock_github(
            ResponseTemplate::new(201).set_body_json(json!({ "id": "sub_2" })),
            sse(""),
            sse(""),
        )
        .await;
        Mock::given(method("POST"))
            .respond_with(created())
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        // Slow enough for a subscription that did not wait to get ahead of it.
        Mock::given(method("DELETE"))
            .respond_with(ResponseTemplate::new(204).set_delay(Duration::from_secs(1)))
            .with_priority(1)
            .mount(&server)
            .await;
        let client = client_for(&server);
        subscriptions.watch(client, Pass::MergedClose, "fixture-first", PR_URL);
        receive(&mut received).await;

        subscriptions.unwatch_except(Pass::MergedClose, "fixture-first", &[]);
        subscriptions.watch(client, Pass::MergedClose, "fixture-first", PR_URL);
        let reported = receive(&mut received).await;

        // The first one is still recorded unless its deletion was waited for.
        assert_eq!(
            (reported, records(&sessions_dir)),
            (check(), vec!["sub_2".to_string()]),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn ignores_the_end_of_a_watch_that_has_been_replaced(harness: Harness) {
        let Harness {
            mut subscriptions, ..
        } = harness;
        let server = mock_github(ResponseTemplate::new(422), sse(""), sse("")).await;
        let client = client_for(&server);
        for _ in 0..2 {
            subscriptions.watch(client, Pass::MergedClose, "fixture-first", PR_URL);
            settle(&mut subscriptions).await;
        }

        assert_eq!(
            [subscriptions.end(PR_URL, 1), subscriptions.end(PR_URL, 2)],
            [
                BTreeSet::new(),
                BTreeSet::from([(Pass::MergedClose, "fixture-first".to_string())])
            ],
        );
    }

    #[rstest]
    #[tokio::test]
    async fn forgets_a_pull_request_that_no_session_waits_on(harness: Harness) {
        let Harness {
            mut subscriptions, ..
        } = harness;
        let server = mock_github(created(), sse(""), sse("")).await;
        subscriptions.watch(
            client_for(&server),
            Pass::MergedClose,
            "fixture-first",
            PR_URL,
        );
        subscriptions.unwatch_except(Pass::MergedClose, "fixture-first", &[]);
        settle(&mut subscriptions).await;

        // Any session leaving clears out what has finished since.
        subscriptions.unwatch_except(Pass::MergedClose, "fixture-second", &[]);

        assert_eq!(subscriptions.watches.len(), 0);
    }

    #[rstest]
    #[tokio::test]
    async fn deletes_the_subscriptions_an_earlier_daemon_left_behind() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/event-subscriptions/sub_1"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        // One that has expired since.
        Mock::given(method("DELETE"))
            .and(path("/event-subscriptions/sub_2"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        let sessions_dir = TempDir::new().expect("temp dir");
        for id in ["sub_1", "sub_2"] {
            store::record_event_subscription(sessions_dir.path(), id, PR_URL).expect("record");
        }
        let client = client_for(&server);

        delete_leftovers(sessions_dir.path(), || Ok(client)).await;

        // Sent together, so in either order.
        let mut deletions = writes(&server).await;
        deletions.sort();
        assert_eq!(
            (deletions, records(&sessions_dir)),
            (
                vec![
                    "DELETE /event-subscriptions/sub_1".to_string(),
                    "DELETE /event-subscriptions/sub_2".to_string(),
                ],
                Vec::<String>::new(),
            ),
        );
    }

    #[rstest]
    #[tokio::test(start_paused = true)]
    async fn unanswered_deletions_are_waited_for_together() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .respond_with(ResponseTemplate::new(204).set_delay(Duration::from_secs(60)))
            .mount(&server)
            .await;
        let sessions_dir = TempDir::new().expect("temp dir");
        for id in ["sub_1", "sub_2"] {
            store::record_event_subscription(sessions_dir.path(), id, PR_URL).expect("record");
        }
        let client = client_for(&server);
        let started_at = tokio::time::Instant::now();

        delete_leftovers(sessions_dir.path(), || Ok(client)).await;

        // The time one request is given.
        assert_eq!(
            (started_at.elapsed().as_secs(), records(&sessions_dir)),
            (15, Vec::<String>::new()),
        );
    }
}
