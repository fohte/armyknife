//! Finds the user's own messages in the part of the conversation that a client
//! has not loaded.

use anyhow::Result;
use axum::Json;
use axum::extract::Path as AxumPath;
use axum::extract::Query;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use super::conversation::load_conversation_with_queued_prompts_for_range;
use super::epoch_cursor::MessageEpochCursor;
use super::messages_api::insert_until_done_result_events;
use super::routes::MessagesRouteState;
use super::{ChatItem, UserContentPart};
use crate::commands::agent::watch_web::actions::is_command_result_message;

#[derive(Deserialize)]
pub(super) struct OwnMessageQuery {
    before: Option<usize>,
    after: Option<usize>,
    epoch: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct OwnMessagesQuery {
    before: usize,
    epoch: Option<String>,
}

#[derive(Serialize)]
struct OwnMessagesResponse {
    /// Conversation items before the position, the user's or not. Unlike the
    /// queried `before`, this and each `index` count from the conversation start.
    count: usize,
    messages: Vec<OwnMessageEntry>,
}

#[derive(Serialize)]
struct OwnMessageEntry {
    id: String,
    index: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    timestamp: Option<String>,
    text: String,
}

const SUMMARY_CHAR_LIMIT: usize = 200;

#[derive(Clone, Copy)]
enum Direction {
    Before(usize),
    After(usize),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OwnMessageResponse {
    message_id: Option<String>,
}

pub(super) async fn get_own_message(
    State(state): State<MessagesRouteState>,
    AxumPath(session_id): AxumPath<String>,
    Query(query): Query<OwnMessageQuery>,
) -> Response {
    let direction = match (query.before, query.after) {
        (Some(before), None) => Direction::Before(before),
        (None, Some(after)) => Direction::After(after),
        _ => return StatusCode::BAD_REQUEST.into_response(),
    };
    let epoch = query.epoch;
    if epoch.as_deref().is_some_and(str::is_empty) {
        return StatusCode::BAD_REQUEST.into_response();
    }

    respond_with_conversation(state, session_id, epoch, move |messages, epoch_start| {
        Some(OwnMessageResponse {
            message_id: epoch_start.and_then(|start| find_own_message(messages, start, direction)),
        })
    })
    .await
}

pub(super) async fn get_own_messages(
    State(state): State<MessagesRouteState>,
    AxumPath(session_id): AxumPath<String>,
    Query(query): Query<OwnMessagesQuery>,
) -> Response {
    let epoch = query.epoch;
    if epoch.as_deref().is_some_and(str::is_empty) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let before = query.before;

    // An unknown epoch is not an empty list, which would claim that nothing of
    // the user's is there.
    respond_with_conversation(state, session_id, epoch, move |messages, epoch_start| {
        epoch_start.map(|start| list_own_messages(messages, start.saturating_add(before)))
    })
    .await
}

/// Answers from the whole conversation and the index where `epoch` starts in it,
/// or with 404 when there is no conversation or `answer` has nothing to say.
async fn respond_with_conversation<T: Serialize + Send + 'static>(
    (load_session, load_user_marker, loaders): MessagesRouteState,
    session_id: String,
    epoch: Option<String>,
    answer: impl FnOnce(&[ChatItem], Option<usize>) -> Option<T> + Send + 'static,
) -> Response {
    match tokio::task::spawn_blocking(move || -> Result<Option<T>> {
        // The positions count the same list as `/messages`, so both load it alike.
        let Some(mut conversation) = load_conversation_with_queued_prompts_for_range(
            &session_id,
            |id| load_session(id),
            |id| load_user_marker(id),
            &loaders,
            epoch.as_deref(),
            None,
            true,
        )?
        else {
            return Ok(None);
        };
        insert_until_done_result_events(&mut conversation.messages, &session_id, &loaders)?;
        let epoch_start = match epoch.as_deref() {
            None => Some(0),
            Some(epoch) => MessageEpochCursor::decode(epoch)
                .and_then(|cursor| cursor.find_start(&conversation.messages)),
        };
        Ok(answer(&conversation.messages, epoch_start))
    })
    .await
    {
        Ok(Ok(Some(response))) => Json(response).into_response(),
        Ok(Ok(None)) => StatusCode::NOT_FOUND.into_response(),
        Ok(Err(error)) => {
            tracing::warn!(%error, "failed to find own messages");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
        Err(error) => {
            tracing::error!(%error, "own message worker failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

fn list_own_messages(messages: &[ChatItem], before: usize) -> OwnMessagesResponse {
    let count = before.min(messages.len());
    OwnMessagesResponse {
        count,
        messages: messages[..count]
            .iter()
            .enumerate()
            .filter_map(|(index, message)| own_message_entry(index, message))
            .collect(),
    }
}

fn own_message_entry(index: usize, message: &ChatItem) -> Option<OwnMessageEntry> {
    let id = own_message_id(message)?.clone();
    let (timestamp, text) = match message {
        ChatItem::User {
            timestamp, text, ..
        } => (timestamp, summary_line(text).unwrap_or_default().to_owned()),
        ChatItem::UserWithContent {
            timestamp, content, ..
        } => (timestamp, content_summary(content)),
        _ => return None,
    };
    Some(OwnMessageEntry {
        id,
        index,
        timestamp: timestamp.clone(),
        text: text.chars().take(SUMMARY_CHAR_LIMIT).collect(),
    })
}

fn content_summary(content: &[UserContentPart]) -> String {
    let text = content
        .iter()
        .filter_map(|part| match part {
            UserContentPart::Text { text } => Some(text.as_str()),
            UserContentPart::Image { .. } | UserContentPart::File { .. } => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    let has_image = content
        .iter()
        .any(|part| matches!(part, UserContentPart::Image { .. }));
    summary_line(&text)
        .unwrap_or(if has_image { "Image" } else { "File" })
        .to_owned()
}

/// The first line that says something of the user's own, or the first quoted
/// line when the message only quotes. The web's `ownMessageFirstLine` applies the
/// same rule to the messages it has loaded.
fn summary_line(text: &str) -> Option<&str> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    lines
        .clone()
        .find(|line| !line.starts_with('>'))
        .or_else(|| lines.next())
}

fn find_own_message(
    messages: &[ChatItem],
    epoch_start: usize,
    direction: Direction,
) -> Option<String> {
    let position = |index: usize| epoch_start.saturating_add(index).min(messages.len());
    match direction {
        Direction::Before(before) => messages[..position(before)]
            .iter()
            .rev()
            .find_map(own_message_id),
        Direction::After(after) => messages[position(after)..].iter().find_map(own_message_id),
    }
    .cloned()
}

// The same messages that the web marks with `data-own-message`.
fn own_message_id(message: &ChatItem) -> Option<&String> {
    let (id, from, text) = match message {
        ChatItem::User { id, from, text, .. } => (id, from, Some(text.clone())),
        ChatItem::UserWithContent {
            id, from, content, ..
        } => (
            id,
            from,
            content
                .iter()
                .map(|part| match part {
                    UserContentPart::Text { text } => Some(text.as_str()),
                    UserContentPart::Image { .. } | UserContentPart::File { .. } => None,
                })
                .collect::<Option<Vec<_>>>()
                .map(|parts| parts.join("\n")),
        ),
        _ => return None,
    };
    if from.as_deref().is_some_and(|from| !from.is_empty())
        || text.as_deref().is_some_and(is_command_result_message)
    {
        return None;
    }
    id.as_ref()
}

#[cfg(test)]
mod tests {
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use indoc::indoc;
    use rstest::rstest;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::super::routes_with_queued_prompts_and_peer_out_messages;
    use super::*;
    use crate::commands::agent::types::{Engine, Session};

    fn user(from: Option<&str>, text: &str) -> ChatItem {
        ChatItem::User {
            id: Some("fixture-message".to_owned()),
            text: text.to_owned(),
            rewind_id: None,
            queued_prompt_id: None,
            timestamp: None,
            from: from.map(str::to_owned),
        }
    }

    const EXITED: &str = indoc! {"
        Command exited with code 0 in /fixture/project.

        Command:
        ```
        $ printf sample
        ```

        Output:
        ```
        sample
        ```"};

    const CANCELLED: &str = indoc! {"
        Command cancelled in /fixture/project.

        Run from todo-1, which is still open.

        Command:
        ```
        $ printf sample
        ```

        Output:
        ```
        (empty)
        ```"};

    const TIMED_OUT: &str = indoc! {"
        Command timed out after 10 minutes in /fixture/project.

        Command:
        ```
        $ printf sample
        ```

        stdout:
        ```
        sample
        ```

        stderr:
        ```
        (empty)
        ```"};

    #[rstest]
    #[case::typed(user(None, "Fix the sample bug"), true)]
    #[case::empty_sender(user(Some(""), "Fix the sample bug"), true)]
    #[case::other_session(user(Some("Sample session"), "Fix the sample bug"), false)]
    #[case::exited_result(user(None, EXITED), false)]
    #[case::cancelled_result(user(None, CANCELLED), false)]
    #[case::timed_out_result(user(None, TIMED_OUT), false)]
    #[case::quoted_result_with_a_question(user(None, &format!(indoc! {"
        {}

        Why?"}, EXITED)), true)]
    #[case::result_text_beside_a_file(
        ChatItem::UserWithContent {
            content: vec![
                UserContentPart::Text { text: EXITED.to_owned() },
                UserContentPart::File { name: "sample.txt".to_owned() },
            ],
            id: Some("fixture-message".to_owned()),
            rewind_id: None,
            queued_prompt_id: None,
            timestamp: None,
            from: None,
        },
        true
    )]
    fn counts_own_messages(#[case] message: ChatItem, #[case] own: bool) {
        assert_eq!(
            own_message_id(&message).map(String::as_str),
            own.then_some("fixture-message"),
        );
    }

    fn human(content: impl Into<String>) -> (Value, String) {
        (json!({"kind": "human"}), content.into())
    }

    fn turns() -> Vec<(Value, String)> {
        (0..60)
            .map(|turn| human(format!("Fixture user message {turn}")))
            .collect()
    }

    // Each user record gets a reply, so the message of turn n is at index 2n.
    // `path` follows `/sessions/`, with EPOCH standing for one that starts at
    // index 30.
    async fn get_from(users: &[(Value, String)], path: &str) -> (StatusCode, Option<Value>) {
        let directory = tempfile::tempdir().unwrap();
        let transcript_path = directory.path().join("fixture.jsonl");
        let mut previous_id: Option<String> = None;
        let mut records = Vec::new();
        for (turn, (origin, content)) in users.iter().enumerate() {
            let user_id = format!("fixture-user-{turn}");
            let assistant_id = format!("fixture-assistant-{turn}");
            records.push(
                json!({
                    "type": "user",
                    "uuid": user_id,
                    "parentUuid": previous_id,
                    "origin": origin,
                    "timestamp": "2026-01-01T00:00:00Z",
                    "message": {"content": content},
                })
                .to_string(),
            );
            records.push(
                json!({
                    "type": "assistant",
                    "uuid": assistant_id,
                    "parentUuid": user_id,
                    "message": {"content": [{"type": "text", "text": "Fixture reply"}]},
                })
                .to_string(),
            );
            previous_id = Some(assistant_id);
        }
        std::fs::write(&transcript_path, records.join("\n")).unwrap();
        let session: Session = serde_json::from_value(json!({
            "session_id": "fixture-session",
            "cwd": "/fixture/project",
            "status": "ended",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_message": null,
        }))
        .unwrap();
        let session = Session {
            engine: Engine::Claude,
            transcript_path: Some(transcript_path),
            ..session
        };
        let router = routes_with_queued_prompts_and_peer_out_messages(
            move |id| Ok((id == "fixture-session").then(|| session.clone())),
            |_| Ok(None),
            |_| Ok(Vec::new()),
            |_| Ok(Vec::new()),
            |_, _| Ok(()),
        );
        let send = async |uri: String| {
            let response = router
                .clone()
                .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
                .await
                .unwrap();
            let status = response.status();
            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            (status, serde_json::from_slice::<Value>(&body).ok())
        };
        let mut path = path.to_owned();
        if path.contains("EPOCH") {
            // The window around turn 25 starts at index 30, where its epoch counts from.
            let (_, around) =
                send("/sessions/fixture-session/messages?around=fixture-user-25".to_owned()).await;
            path = path.replace("EPOCH", around.unwrap()["epoch"].as_str().unwrap());
        }
        send(format!("/sessions/{path}")).await
    }

    async fn get(query: &str) -> (StatusCode, Option<Value>) {
        get_from(&turns(), &format!("fixture-session/own-message{query}")).await
    }

    fn entry(turn: usize, text: &str) -> Value {
        json!({
            "id": format!("fixture-user-{turn}"),
            "index": turn * 2,
            "timestamp": "2026-01-01T00:00:00+00:00",
            "text": text,
        })
    }

    #[rstest]
    #[case::without_epoch("?before=5", 5, 3)]
    #[case::in_epoch("?before=2&epoch=EPOCH", 32, 16)]
    #[case::at_epoch_start("?before=0&epoch=EPOCH", 30, 15)]
    #[case::nothing_before("?before=0", 0, 0)]
    #[case::past_the_end("?before=500", 120, 60)]
    #[tokio::test]
    async fn lists_the_own_messages_before_a_position(
        #[case] query: &str,
        #[case] count: usize,
        #[case] listed_turns: usize,
    ) {
        let messages = (0..listed_turns)
            .map(|turn| entry(turn, &format!("Fixture user message {turn}")))
            .collect::<Vec<_>>();

        assert_eq!(
            get_from(&turns(), &format!("fixture-session/own-messages{query}")).await,
            (
                StatusCode::OK,
                Some(json!({ "count": count, "messages": messages })),
            ),
        );
    }

    #[tokio::test]
    async fn leaves_messages_that_are_not_the_users_out_of_the_list() {
        let users = [
            human("Fix the sample bug"),
            human(EXITED),
            (
                json!({"kind": "peer", "from": "fixture-peer-session"}),
                "Sample report".to_owned(),
            ),
        ];

        assert_eq!(
            get_from(&users, "fixture-session/own-messages?before=6").await,
            (
                StatusCode::OK,
                Some(json!({ "count": 6, "messages": [entry(0, "Fix the sample bug")] })),
            ),
        );
    }

    fn with_content(content: Vec<UserContentPart>) -> ChatItem {
        ChatItem::UserWithContent {
            content,
            id: Some("fixture-message".to_owned()),
            rewind_id: None,
            queued_prompt_id: None,
            timestamp: None,
            from: None,
        }
    }

    fn image() -> UserContentPart {
        UserContentPart::Image {
            source: "/api/images/fixture-image".to_owned(),
            available: true,
        }
    }

    fn file() -> UserContentPart {
        UserContentPart::File {
            name: "sample.txt".to_owned(),
        }
    }

    #[rstest]
    #[case::first_line(
        user(None, indoc! {"

              Fix the sample bug
            Then test it"}),
        "Fix the sample bug"
    )]
    #[case::after_a_quote(
        user(None, indoc! {"
            > Sample reply

              > More
            Why?"}),
        "Why?"
    )]
    #[case::quote_only(
        user(None, indoc! {"

            > Sample reply
            > More"}),
        "> Sample reply"
    )]
    #[case::image_only(with_content(vec![file(), image()]), "Image")]
    #[case::file_only(with_content(vec![file()]), "File")]
    #[case::text_beside_an_image(
        with_content(vec![image(), UserContentPart::Text { text: "Look".to_owned() }]),
        "Look"
    )]
    #[case::long_line(user(None, &"あ".repeat(201)), &"あ".repeat(200))]
    fn summarizes_a_message_in_one_line(#[case] message: ChatItem, #[case] text: &str) {
        assert_eq!(
            serde_json::to_value(own_message_entry(0, &message)).unwrap(),
            json!({ "id": "fixture-message", "index": 0, "text": text }),
        );
    }

    #[rstest]
    #[case::no_position("fixture-session/own-messages", StatusCode::BAD_REQUEST)]
    #[case::non_numeric_position(
        "fixture-session/own-messages?before=first",
        StatusCode::BAD_REQUEST
    )]
    #[case::empty_epoch(
        "fixture-session/own-messages?before=1&epoch=",
        StatusCode::BAD_REQUEST
    )]
    #[case::unknown_epoch(
        "fixture-session/own-messages?before=1&epoch=unknown",
        StatusCode::NOT_FOUND
    )]
    #[case::unknown_session("missing-session/own-messages?before=1", StatusCode::NOT_FOUND)]
    #[tokio::test]
    async fn rejects_a_list_request(#[case] path: &str, #[case] status: StatusCode) {
        assert_eq!(get_from(&turns(), path).await, (status, None));
    }

    #[rstest]
    #[case::before("?before=10", json!("fixture-user-4"))]
    #[case::after("?after=11", json!("fixture-user-6"))]
    #[case::before_in_epoch("?before=0&epoch=EPOCH", json!("fixture-user-14"))]
    #[case::after_in_epoch("?after=1&epoch=EPOCH", json!("fixture-user-16"))]
    #[case::nothing_before("?before=0", Value::Null)]
    #[case::nothing_after("?after=500", Value::Null)]
    #[case::unknown_epoch("?before=10&epoch=unknown", Value::Null)]
    #[tokio::test]
    async fn finds_the_own_message_by_position(#[case] query: &str, #[case] message_id: Value) {
        assert_eq!(
            get(query).await,
            (StatusCode::OK, Some(json!({ "messageId": message_id }))),
        );
    }

    #[rstest]
    #[case::both_directions("?before=1&after=1")]
    #[case::no_direction("")]
    #[case::empty_epoch("?before=1&epoch=")]
    #[case::non_numeric_index("?before=first")]
    #[tokio::test]
    async fn rejects_an_invalid_query(#[case] query: &str) {
        assert_eq!(get(query).await, (StatusCode::BAD_REQUEST, None));
    }
}
