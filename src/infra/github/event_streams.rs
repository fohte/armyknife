//! GitHub Event Streams: subscribe to pull request changes and receive them over SSE.
//!
//! The API is in public preview:
//! <https://docs.github.com/en/integrations/how-tos/using-github-event-streams>

mod frame_reader;

use std::time::Duration;

use futures_util::{StreamExt, TryStreamExt};
use reqwest::header::{ACCEPT, RETRY_AFTER};
use reqwest::{RequestBuilder, Response, StatusCode};
use serde::Deserialize;
use serde_json::json;

use self::frame_reader::{Frame, FrameReader};
use super::client::GitHubClient;
use super::error::{Result, api_error_from_response};

const MIN_RETRY_DELAY: Duration = Duration::from_secs(1);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(60);
/// The HTTP client sets no timeout of its own, so a stalled request would never return.
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(15);
/// A rate limit that does not lift would otherwise have subscribing retried for good.
const SUBSCRIBE_RATE_LIMIT_RETRIES: u32 = 5;

#[derive(Deserialize)]
struct Subscription {
    id: String,
}

impl GitHubClient {
    /// Subscribe to state changes (merged, closed, reopened, ...) and submitted reviews of the
    /// pull request at `pr_url` and return the subscription ID. An existing subscription for it is
    /// returned as is.
    ///
    /// Retried with backoff until GitHub accepts the request or rejects it with a client error
    /// other than 429. A 429 is retried [`SUBSCRIBE_RATE_LIMIT_RETRIES`] times. A response body
    /// that cannot be read is an error and is not retried.
    pub async fn create_event_subscription(&self, pr_url: &str) -> Result<String> {
        let body = json!({
            "resource_url": pr_url,
            "event_types": [
                "com.github.pull_request.state.changed.v1",
                "com.github.pull_request.review.submitted.v1",
            ],
        });
        let request = || self.http.post(self.url("/event-subscriptions")).json(&body);
        let response =
            send_with_backoff(pr_url, &mut 0, SUBSCRIBE_RATE_LIMIT_RETRIES, request).await?;
        let subscription: Subscription =
            tokio::time::timeout(RESPONSE_TIMEOUT, response.json()).await??;
        Ok(subscription.id)
    }

    /// Delete a subscription. Its open streams stay open, so drop them first.
    ///
    /// Not retried: a subscription left behind expires within 24 hours.
    pub async fn delete_event_subscription(&self, id: &str) -> Result<()> {
        let route = format!("/event-subscriptions/{id}");
        tokio::time::timeout(RESPONSE_TIMEOUT, self.rest_delete(&route)).await?
    }

    /// The events of a subscription. It connects on the first [`EventStream::next_event`].
    pub fn event_stream(&self, subscription_id: &str) -> EventStream<'_> {
        EventStream {
            client: self,
            route: format!("/event-subscriptions/{subscription_id}/events"),
            reader: None,
            failures: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamEvent {
    /// The stream connected or reconnected. Changes made while it was down are not replayed.
    Connected,
    /// The pull request changed; the event does not say how.
    Changed,
    /// The subscription expired or access was lost, so this stream is over.
    SubscriptionEnded,
}

/// A subscription's event stream, which reconnects whenever the connection is lost.
pub struct EventStream<'a> {
    client: &'a GitHubClient,
    route: String,
    reader: Option<FrameReader>,
    /// Failed requests and lost connections since the stream last delivered anything.
    failures: u32,
}

impl EventStream<'_> {
    /// Wait for the next event. An error means that GitHub refused the stream for good.
    pub async fn next_event(&mut self) -> Result<StreamEvent> {
        loop {
            let Some(reader) = &mut self.reader else {
                let request = || {
                    self.client
                        .http
                        .get(self.client.url(&self.route))
                        .header(ACCEPT, "text/event-stream")
                };
                // A stream already subscribed to is waited for however long it is rate-limited.
                let response =
                    send_with_backoff(&self.route, &mut self.failures, u32::MAX, request).await?;
                let body = response.bytes_stream().map_ok(|chunk| chunk.to_vec());
                self.reader = Some(FrameReader::new(body.boxed()));
                return Ok(StreamEvent::Connected);
            };
            match reader.next_frame().await {
                // Only traffic proves that the stream works: one that is closed right after being
                // accepted must keep backing off.
                Some(Frame::Heartbeat) => self.failures = 0,
                Some(Frame::Changed) => {
                    self.failures = 0;
                    return Ok(StreamEvent::Changed);
                }
                Some(Frame::SubscriptionEnded) => return Ok(StreamEvent::SubscriptionEnded),
                frame @ (Some(Frame::Reconnect) | None) => {
                    tracing::info!(
                        event = "github.event_stream.disconnected",
                        resource = %self.route,
                        requested = frame.is_some(),
                    );
                    self.reader = None;
                    self.failures += 1;
                }
            }
        }
    }
}

/// Send a request until it succeeds or GitHub rejects it for good, backing off after failures.
/// The 429 that follows `rate_limit_retries` of them is a rejection too.
async fn send_with_backoff(
    resource: &str,
    failures: &mut u32,
    mut rate_limit_retries: u32,
    request: impl Fn() -> RequestBuilder,
) -> Result<Response> {
    let mut retry_after = Duration::ZERO;
    loop {
        if *failures > 0 {
            // A failed or lost connection triggers this backoff; no state is checked during it.
            // ast-grep-ignore: no-polling-timer
            tokio::time::sleep(retry_delay(*failures).max(retry_after)).await;
        }
        let (reason, delay) = match tokio::time::timeout(RESPONSE_TIMEOUT, request().send()).await {
            Ok(Ok(response)) if response.status().is_success() => return Ok(response),
            Ok(Ok(response)) => {
                let status = response.status();
                // The API docs say not to retry a 403 or 404, and the other client errors need a
                // new token or request. So all but 429 are final, even a rate-limit 403.
                let retried_rate_limit =
                    status == StatusCode::TOO_MANY_REQUESTS && rate_limit_retries > 0;
                if retried_rate_limit {
                    rate_limit_retries -= 1;
                } else if status.is_client_error() {
                    let body = tokio::time::timeout(RESPONSE_TIMEOUT, response.json()).await;
                    let body = match body {
                        Ok(Ok(body)) => body,
                        _ => serde_json::Value::Null,
                    };
                    return Err(api_error_from_response(status.as_u16(), &body).into());
                }
                let delay = response
                    .headers()
                    .get(RETRY_AFTER)
                    .and_then(|value| value.to_str().ok()?.parse::<u64>().ok())
                    .map_or(Duration::ZERO, Duration::from_secs);
                (status.to_string(), delay)
            }
            Ok(Err(error)) => (error.to_string(), Duration::ZERO),
            Err(elapsed) => (elapsed.to_string(), Duration::ZERO),
        };
        retry_after = delay;
        *failures += 1;
        tracing::warn!(
            event = "github.event_stream.request_failed",
            resource,
            failures = *failures,
            %reason,
        );
    }
}

/// Exponential backoff with up to 50% jitter, so that streams lost together do not all reconnect
/// at once.
fn retry_delay(failures: u32) -> Duration {
    let delay = MIN_RETRY_DELAY
        .saturating_mul(2u32.saturating_pow(failures.saturating_sub(1)))
        .min(MAX_RETRY_DELAY);
    let jitter = uuid::Uuid::new_v4().as_u128() % (delay.as_millis() / 2);
    delay + Duration::from_millis(jitter as u64)
}

#[cfg(test)]
mod tests {
    use indoc::indoc;
    use rstest::rstest;
    use wiremock::matchers::{body_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::shared::testing::capture_json_events_async;

    fn client_for(server: &MockServer) -> GitHubClient {
        GitHubClient::with_base_url(&server.uri(), "test-token").unwrap()
    }

    fn sse(body: &str) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_raw(body, "text/event-stream")
    }

    #[rstest]
    #[tokio::test]
    async fn should_subscribe_to_state_changes_of_the_pull_request() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/event-subscriptions"))
            .and(body_json(json!({
                "resource_url": "https://github.com/owner/repo/pull/1",
                "event_types": [
                    "com.github.pull_request.state.changed.v1",
                    "com.github.pull_request.review.submitted.v1",
                ],
            })))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": "sub_1" })))
            .mount(&server)
            .await;

        let id = client_for(&server)
            .create_event_subscription("https://github.com/owner/repo/pull/1")
            .await
            .unwrap();

        assert_eq!(id, "sub_1");
    }

    #[rstest]
    #[tokio::test]
    async fn should_not_retry_a_rejected_subscription() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(422)
                    .set_body_json(json!({ "message": "Subscription limit exceeded" })),
            )
            .expect(1)
            .mount(&server)
            .await;

        let error = client_for(&server)
            .create_event_subscription("https://github.com/owner/repo/pull/1")
            .await
            .unwrap_err();

        assert_eq!(
            error.to_string(),
            "GitHub API error: Subscription limit exceeded (HTTP 422)"
        );
    }

    #[rstest]
    #[tokio::test]
    async fn should_give_up_on_a_rate_limit_that_outlasts_its_retries() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(429).set_body_json(json!({ "message": "Rate limited" })),
            )
            .expect(2)
            .mount(&server)
            .await;
        let client = client_for(&server);

        // One retry, so that the test sleeps only once.
        let error = send_with_backoff("resource", &mut 0, 1, || {
            client.http.post(client.url("/event-subscriptions"))
        })
        .await
        .unwrap_err();

        assert_eq!(
            error.to_string(),
            "GitHub API error: Rate limited (HTTP 429)"
        );
    }

    #[rstest]
    #[tokio::test]
    async fn should_delete_the_subscription() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/event-subscriptions/sub_1"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;

        let result = client_for(&server).delete_event_subscription("sub_1").await;

        assert_eq!(result.map_err(|error| error.to_string()), Ok(()));
    }

    #[rstest]
    #[tokio::test(start_paused = true)]
    async fn should_give_up_on_a_deletion_that_gets_no_response() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .respond_with(ResponseTemplate::new(204).set_delay(Duration::from_secs(60)))
            .mount(&server)
            .await;

        let error = client_for(&server)
            .delete_event_subscription("sub_1")
            .await
            .unwrap_err();

        assert_eq!(error.to_string(), "deadline has elapsed");
    }

    #[rstest]
    #[tokio::test]
    async fn should_reconnect_after_the_connection_is_lost() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/event-subscriptions/sub_1/events"))
            .respond_with(sse(indoc! {r#"
                : heartbeat

                event: com.github.pull_request.state.changed.v1
                data: {}

            "#}))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/event-subscriptions/sub_1/events"))
            .respond_with(sse(indoc! {r#"
                event: github.stream.end
                data: {"outcome":"subscription_ended"}

            "#}))
            .mount(&server)
            .await;
        let client = client_for(&server);
        let mut stream = client.event_stream("sub_1");

        let mut events = Vec::new();
        for _ in 0..4 {
            events.push(stream.next_event().await.unwrap());
        }

        assert_eq!(
            events,
            vec![
                StreamEvent::Connected,
                StreamEvent::Changed,
                StreamEvent::Connected,
                StreamEvent::SubscriptionEnded,
            ]
        );
    }

    #[rstest]
    #[case::forbidden(403)]
    #[case::not_found(404)]
    #[case::unprocessable(422)]
    #[tokio::test]
    async fn should_not_retry_a_rejected_request(#[case] status: u16) {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(status).set_body_json(json!({ "message": "Rejected" })),
            )
            .expect(1)
            .mount(&server)
            .await;
        let client = client_for(&server);

        let error = client.event_stream("sub_1").next_event().await.unwrap_err();

        assert_eq!(
            error.to_string(),
            format!("GitHub API error: Rejected (HTTP {status})")
        );
    }

    #[rstest]
    #[case::rate_limited(429)]
    #[case::unavailable(503)]
    #[tokio::test]
    async fn should_retry_a_transient_error(#[case] status: u16) {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(status))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .respond_with(sse(""))
            .mount(&server)
            .await;
        let client = client_for(&server);

        let event = client.event_stream("sub_1").next_event().await.unwrap();

        assert_eq!(event, StreamEvent::Connected);
    }

    #[rstest]
    #[tokio::test]
    async fn should_wait_as_long_as_retry_after_asks() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(503).insert_header("retry-after", "2"))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .respond_with(sse(""))
            .mount(&server)
            .await;
        let client = client_for(&server);
        let started_at = std::time::Instant::now();

        let event = client.event_stream("sub_1").next_event().await.unwrap();

        assert_eq!(
            (event, started_at.elapsed() >= Duration::from_secs(2)),
            (StreamEvent::Connected, true),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn should_log_which_pull_request_failed_to_subscribe() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(503))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": "sub_1" })))
            .mount(&server)
            .await;
        let client = client_for(&server);

        let (id, events) = capture_json_events_async(
            tracing::Level::WARN,
            client.create_event_subscription("https://github.com/owner/repo/pull/1"),
        )
        .await;

        assert_eq!(
            (id.unwrap(), events),
            (
                "sub_1".to_string(),
                vec![json!({
                    "event": "github.event_stream.request_failed",
                    "resource": "https://github.com/owner/repo/pull/1",
                    "failures": 1,
                    "reason": "503 Service Unavailable",
                })],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn should_log_which_stream_lost_its_connection() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(sse(""))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        // A final error ends the reconnection, so that the second call returns.
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        let client = client_for(&server);
        let mut stream = client.event_stream("sub_1");

        let (_, events) = capture_json_events_async(tracing::Level::INFO, async {
            stream.next_event().await.unwrap();
            stream.next_event().await.unwrap_err();
        })
        .await;

        assert_eq!(
            events,
            vec![json!({
                "event": "github.event_stream.disconnected",
                "resource": "/event-subscriptions/sub_1/events",
                "requested": false,
            })],
        );
    }

    #[rstest]
    #[case::first(1, 1)]
    #[case::doubled_twice(3, 4)]
    #[case::capped(8, 60)]
    #[case::far_past_the_cap(u32::MAX, 60)]
    fn should_back_off_exponentially_up_to_the_cap(#[case] failures: u32, #[case] base_secs: u64) {
        let base = Duration::from_secs(base_secs);

        let delay = retry_delay(failures);

        assert!(delay >= base && delay < base * 3 / 2, "{delay:?}");
    }
}
