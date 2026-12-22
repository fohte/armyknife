//! Splits the server-sent events of an event stream into frames.

use std::time::Duration;

use futures_util::StreamExt;
use futures_util::stream::BoxStream;
use serde::Deserialize;

/// GitHub sends a heartbeat at least every 15 seconds. The margin keeps a slightly late one from
/// looking like a lost connection.
const IDLE_TIMEOUT: Duration = Duration::from_secs(20);
/// Bounds memory use if a line never ends; real lines are a few hundred bytes.
const MAX_LINE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Frame {
    Heartbeat,
    Changed,
    Reconnect,
    SubscriptionEnded,
}

#[derive(Deserialize)]
struct StreamEnd {
    outcome: String,
}

pub(super) struct FrameReader {
    body: BoxStream<'static, reqwest::Result<Vec<u8>>>,
    buffer: Vec<u8>,
    event: String,
    data: String,
}

impl FrameReader {
    pub(super) fn new(body: BoxStream<'static, reqwest::Result<Vec<u8>>>) -> Self {
        Self {
            body,
            buffer: Vec::new(),
            event: String::new(),
            data: String::new(),
        }
    }

    /// The next frame, or `None` once the connection is lost.
    pub(super) async fn next_frame(&mut self) -> Option<Frame> {
        loop {
            while let Some(end) = self.buffer.iter().position(|&byte| byte == b'\n') {
                let line: Vec<u8> = self.buffer.drain(..=end).collect();
                if let Some(frame) = self.read_line(String::from_utf8_lossy(&line).trim_end()) {
                    return Some(frame);
                }
            }
            if self.buffer.len() > MAX_LINE_BYTES {
                return None;
            }
            // Silence, the end of the body and a read error all mean that the connection is lost.
            let chunk = tokio::time::timeout(IDLE_TIMEOUT, self.body.next())
                .await
                .ok()??
                .ok()?;
            self.buffer.extend(chunk);
        }
    }

    fn read_line(&mut self, line: &str) -> Option<Frame> {
        // The heartbeat is a comment line.
        if line.starts_with(':') {
            return Some(Frame::Heartbeat);
        }
        // A blank line ends an event.
        if line.is_empty() {
            let event = std::mem::take(&mut self.event);
            let data = std::mem::take(&mut self.data);
            return (!data.is_empty()).then(|| event_frame(&event, &data));
        }
        match line.split_once(':') {
            Some(("event", value)) => self.event = value.trim_start().to_string(),
            Some(("data", value)) => self.data = value.trim_start().to_string(),
            _ => {}
        }
        None
    }
}

fn event_frame(event: &str, data: &str) -> Frame {
    if event != "github.stream.end" {
        return Frame::Changed;
    }
    match serde_json::from_str::<StreamEnd>(data) {
        Ok(end) if end.outcome == "subscription_ended" => Frame::SubscriptionEnded,
        // `reconnect`, or an outcome added later: reconnecting fails if the subscription is gone.
        _ => Frame::Reconnect,
    }
}

#[cfg(test)]
mod tests {
    use futures_util::stream;
    use indoc::indoc;
    use rstest::rstest;

    use super::*;

    fn body_of(text: &str, chunk_size: usize) -> BoxStream<'static, reqwest::Result<Vec<u8>>> {
        let chunks: Vec<reqwest::Result<Vec<u8>>> = text
            .as_bytes()
            .chunks(chunk_size)
            .map(|chunk| Ok(chunk.to_vec()))
            .collect();
        stream::iter(chunks).boxed()
    }

    async fn read_frames(body: BoxStream<'static, reqwest::Result<Vec<u8>>>) -> Vec<Frame> {
        let mut reader = FrameReader::new(body);
        let mut frames = Vec::new();
        while let Some(frame) = reader.next_frame().await {
            frames.push(frame);
        }
        frames
    }

    #[rstest]
    #[case::change(
        indoc! {r#"
            : heartbeat

            id: 1
            event: com.github.pull_request.state.changed.v1
            data: {"data":{"api_url":"https://api.github.com/repos/owner/repo/pulls/1"}}

        "#},
        vec![Frame::Heartbeat, Frame::Changed],
    )]
    #[case::end_to_reconnect(
        indoc! {r#"
            event: github.stream.end
            data: {"outcome":"reconnect"}

        "#},
        vec![Frame::Reconnect],
    )]
    #[case::end_with_an_unknown_outcome(
        indoc! {r#"
            event: github.stream.end
            data: {"outcome":"paused"}

        "#},
        vec![Frame::Reconnect],
    )]
    #[case::end_of_subscription(
        indoc! {r#"
            event: github.stream.end
            data: {"outcome":"subscription_ended","reason":"expired"}

        "#},
        vec![Frame::SubscriptionEnded],
    )]
    #[tokio::test]
    async fn should_read_frames(
        #[case] text: &str,
        #[case] expected: Vec<Frame>,
        #[values(1, 1024)] chunk_size: usize,
    ) {
        assert_eq!(read_frames(body_of(text, chunk_size)).await, expected);
    }

    #[rstest]
    #[case::silent_past_the_heartbeat_interval(
        indoc! {"
            : heartbeat
        "}.to_string(),
        vec![Frame::Heartbeat],
        20,
    )]
    #[case::sending_a_line_that_never_ends("a".repeat(MAX_LINE_BYTES + 1), vec![], 0)]
    #[tokio::test(start_paused = true)]
    async fn should_give_up_on_a_broken_connection(
        #[case] text: String,
        #[case] expected: Vec<Frame>,
        #[case] waited_secs: u64,
    ) {
        let body = body_of(&text, 1024).chain(stream::pending()).boxed();
        let started_at = tokio::time::Instant::now();

        let frames = read_frames(body).await;

        assert_eq!(
            (frames, started_at.elapsed().as_secs()),
            (expected, waited_secs),
        );
    }
}
