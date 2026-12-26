use std::io::ErrorKind;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use anyhow::{Context, anyhow};
use serde_json::{Value, json};
use tungstenite::{Message, WebSocket};

use crate::commands::agent::types::ReasoningEffort;

use super::{DeliveryError, RequestError, RpcRequest};
mod history;
mod orphan;
mod resume;
mod turn_status;
use history::{
    MatchingItemSnapshot, has_completed_turn_notification, has_recorded_message,
    has_user_message_notification, is_terminal_turn_status, matching_user_message_snapshot,
    turn_status,
};
pub(crate) use orphan::{LatestTurnStatusRead, RunningTurn, running_turn};
use resume::{
    ResumeRetryTiming, THREAD_RESUME_RETRY_INTERVAL, is_unloaded_thread_rejection,
    resume_thread_with_retry, resume_unloaded_thread,
};
pub(super) use resume::{confirms_missing_rollout, resume_thread_once};
use turn_status::latest_turn_details_raw;
pub(super) use turn_status::{
    latest_turn_details, latest_turn_details_until, latest_turn_status,
    latest_turn_status_and_error_message, latest_turn_status_and_error_message_raw,
};

const PRE_TURN_TURNS_LIST_REQUEST_ID: u64 = 2;
pub(super) const THREAD_RESUME_REQUEST_ID: u64 = 4;
pub(super) const THREAD_TURNS_LIST_REQUEST_ID: u64 = 5;
const NEXT_THREAD_TURNS_LIST_REQUEST_ID: u64 = 6;
const RECOVERY_THREAD_RESUME_REQUEST_ID: u64 = 7;
const RETRY_TURN_START_REQUEST_ID: u64 = RECOVERY_THREAD_RESUME_REQUEST_ID + 1;
const DELIVERY_TURNS_LIMIT: u32 = 5;
const DELIVERY_POLL_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Clone, Copy)]
enum ItemsView {
    Full,
    NotLoaded,
}

impl ItemsView {
    fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::NotLoaded => "notLoaded",
        }
    }
}

struct DeliveryContext<'a> {
    thread_id: &'a str,
    turn_id: &'a str,
    client_user_message_id: &'a str,
    content: &'a str,
    snapshot: &'a MatchingItemSnapshot,
}

pub(super) fn send_and_confirm(
    socket: &mut WebSocket<UnixStream>,
    thread_id: &str,
    content: &str,
    effort: Option<ReasoningEffort>,
    client_user_message_id: &str,
) -> super::Result<()> {
    send_and_confirm_with_reader(
        socket,
        thread_id,
        content,
        effort,
        client_user_message_id,
        |socket| socket.read(),
    )
}

fn send_and_confirm_with_reader<R>(
    socket: &mut WebSocket<UnixStream>,
    thread_id: &str,
    content: &str,
    effort: Option<ReasoningEffort>,
    client_user_message_id: &str,
    read: R,
) -> super::Result<()>
where
    R: FnMut(&mut WebSocket<UnixStream>) -> tungstenite::Result<Message>,
{
    send_and_confirm_with_retry_timing(
        socket,
        thread_id,
        content,
        effort,
        client_user_message_id,
        ResumeRetryTiming {
            timeout: super::RESPONSE_TIMEOUT,
            interval: THREAD_RESUME_RETRY_INTERVAL,
        },
        read,
    )
}

fn send_and_confirm_with_retry_timing<R>(
    socket: &mut WebSocket<UnixStream>,
    thread_id: &str,
    content: &str,
    effort: Option<ReasoningEffort>,
    client_user_message_id: &str,
    retry_timing: ResumeRetryTiming,
    mut read: R,
) -> super::Result<()>
where
    R: FnMut(&mut WebSocket<UnixStream>) -> tungstenite::Result<Message>,
{
    // History is only used as a comparison baseline; a rejected read must not block delivery.
    let snapshot = match read_turns(
        socket,
        thread_id,
        PRE_TURN_TURNS_LIST_REQUEST_ID,
        DELIVERY_TURNS_LIMIT,
        ItemsView::Full,
    ) {
        Ok((thread, _)) => matching_user_message_snapshot(&thread, content),
        Err(RequestError::Rejected(error)) => {
            tracing::warn!(
                event = "agent.codex_steer.pre_turn_read_rejected",
                session = %thread_id,
                error = %error,
            );
            if error.is_thread_without_turns_error() {
                matching_user_message_snapshot(&json!({"turns": []}), content)
            } else {
                MatchingItemSnapshot::default()
            }
        }
        Err(error) => {
            return Err(DeliveryError::NotDelivered(
                super::request_error_to_anyhow(error)
                    .context("could not read Codex thread before starting the turn"),
            ));
        }
    };

    let (turn_start_response, next_thread_turns_list_request_id) =
        start_turn_with_recovery(socket, thread_id, content, effort, client_user_message_id)?;
    let turn_id = turn_start_response
        .pointer("/turn/id")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            DeliveryError::Unconfirmed(anyhow!(
                "Codex app-server turn/start response did not contain a turn ID"
            ))
        })?;
    let delivery = DeliveryContext {
        thread_id,
        turn_id,
        client_user_message_id,
        content,
        snapshot: &snapshot,
    };

    // `turn/start` only acknowledges queueing, so resume to observe the userMessage item event.
    let (resume_response, resume_notifications) = resume_thread_with_retry(
        socket,
        thread_id,
        retry_timing.timeout,
        retry_timing.interval,
    )
    .map_err(|error| uncertain_request_error(error, "thread/resume"))?;
    resume_response.get("thread").ok_or_else(|| {
        DeliveryError::Unconfirmed(anyhow!(
            "Codex app-server thread/resume response did not contain a thread"
        ))
    })?;
    if has_user_message_notification(
        &resume_notifications,
        turn_id,
        client_user_message_id,
        content,
        &snapshot,
    ) {
        return Ok(());
    }

    let (thread, read_notifications) = read_turns(
        socket,
        thread_id,
        THREAD_TURNS_LIST_REQUEST_ID,
        DELIVERY_TURNS_LIMIT,
        ItemsView::Full,
    )
    .map_err(|error| uncertain_request_error(error, "thread/turns/list"))?;
    if has_recorded_message(
        &thread,
        &read_notifications,
        turn_id,
        client_user_message_id,
        content,
        &snapshot,
    ) {
        return Ok(());
    }

    if has_completed_turn_notification(&resume_notifications, turn_id)
        || has_completed_turn_notification(&read_notifications, turn_id)
    {
        let mut next_read_request_id = next_thread_turns_list_request_id;
        return confirm_after_turn_end(socket, &delivery, &mut next_read_request_id);
    }

    let mut next_read_request_id = next_thread_turns_list_request_id;
    match turn_status(&thread, turn_id) {
        Some(status) if is_terminal_turn_status(status) => {
            confirm_after_turn_end(socket, &delivery, &mut next_read_request_id)
        }
        Some("inProgress") => {
            wait_for_delivery_with_reader(socket, &delivery, &mut next_read_request_id, &mut read)
        }
        Some(status) => Err(DeliveryError::Unconfirmed(anyhow!(
            "Codex app-server returned unknown turn status {status}"
        ))),
        None => {
            wait_for_delivery_with_reader(socket, &delivery, &mut next_read_request_id, &mut read)
        }
    }
}

fn start_turn_with_recovery(
    socket: &mut WebSocket<UnixStream>,
    thread_id: &str,
    content: &str,
    effort: Option<ReasoningEffort>,
    client_user_message_id: &str,
) -> super::Result<(Value, u64)> {
    let initial_request =
        super::turn_start_request(thread_id, content, effort, client_user_message_id);
    match super::send_request_response(socket, &initial_request) {
        Ok(response) => Ok((response, NEXT_THREAD_TURNS_LIST_REQUEST_ID)),
        Err(error) if is_unloaded_thread_rejection(&error, thread_id) => {
            resume_unloaded_thread(socket, thread_id, RECOVERY_THREAD_RESUME_REQUEST_ID).map_err(
                |error| {
                    DeliveryError::NotDelivered(
                        super::request_error_to_anyhow(error)
                            .context("could not resume Codex thread after it was not loaded"),
                    )
                },
            )?;

            let retry = super::turn_start_request_with_id(
                RETRY_TURN_START_REQUEST_ID,
                thread_id,
                content,
                effort,
                client_user_message_id,
            );
            let next_read_request_id =
                RETRY_TURN_START_REQUEST_ID.checked_add(1).ok_or_else(|| {
                    DeliveryError::Unconfirmed(anyhow!(
                        "Codex app-server request ID space was exhausted after retrying turn/start"
                    ))
                })?;
            let response =
                super::send_request_response(socket, &retry).map_err(start_request_error)?;
            Ok((response, next_read_request_id))
        }
        Err(error) => Err(start_request_error(error)),
    }
}

fn wait_for_delivery_with_reader<R>(
    socket: &mut WebSocket<UnixStream>,
    delivery: &DeliveryContext<'_>,
    next_read_request_id: &mut u64,
    mut read: R,
) -> super::Result<()>
where
    R: FnMut(&mut WebSocket<UnixStream>) -> tungstenite::Result<Message>,
{
    loop {
        socket
            .get_ref()
            .set_read_timeout(Some(DELIVERY_POLL_INTERVAL))
            .context("failed to set Codex app-server delivery notification timeout")
            .map_err(DeliveryError::Unconfirmed)?;
        let message = match super::ignore_interrupted_read(read(socket)) {
            Ok(Some(message)) => message,
            Ok(None) => continue,
            Err(error) if is_read_timeout(&error) => {
                let request_id = take_request_id(next_read_request_id)?;
                let (thread, notifications) = read_turns(
                    socket,
                    delivery.thread_id,
                    request_id,
                    DELIVERY_TURNS_LIMIT,
                    ItemsView::Full,
                )
                .map_err(|error| uncertain_request_error(error, "thread/turns/list"))?;
                if has_recorded_message(
                    &thread,
                    &notifications,
                    delivery.turn_id,
                    delivery.client_user_message_id,
                    delivery.content,
                    delivery.snapshot,
                ) {
                    return Ok(());
                }
                if has_completed_turn_notification(&notifications, delivery.turn_id) {
                    return confirm_after_turn_end(socket, delivery, next_read_request_id);
                }
                match turn_status(&thread, delivery.turn_id) {
                    Some(status) if is_terminal_turn_status(status) => {
                        return confirm_after_turn_end(socket, delivery, next_read_request_id);
                    }
                    Some("inProgress") => continue,
                    Some(status) => {
                        return Err(DeliveryError::Unconfirmed(anyhow!(
                            "Codex app-server returned unknown turn status {status}"
                        )));
                    }
                    None => continue,
                }
            }
            Err(error) => {
                return Err(DeliveryError::Unconfirmed(
                    anyhow!(error)
                        .context("failed to read Codex app-server delivery notifications"),
                ));
            }
        };
        match message {
            Message::Text(text) => {
                let notification: Value = serde_json::from_str(&text).map_err(|error| {
                    DeliveryError::Unconfirmed(
                        anyhow!(error)
                            .context("invalid JSON in Codex app-server delivery notification"),
                    )
                })?;
                if has_user_message_notification(
                    std::slice::from_ref(&notification),
                    delivery.turn_id,
                    delivery.client_user_message_id,
                    delivery.content,
                    delivery.snapshot,
                ) {
                    return Ok(());
                }
                if has_completed_turn_notification(
                    std::slice::from_ref(&notification),
                    delivery.turn_id,
                ) {
                    return confirm_after_turn_end(socket, delivery, next_read_request_id);
                }
            }
            Message::Close(frame) => {
                return Err(DeliveryError::Unconfirmed(anyhow!(
                    "Codex app-server closed before delivery was confirmed: {frame:?}"
                )));
            }
            Message::Binary(_) | Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {}
        }
    }
}

fn confirm_after_turn_end(
    socket: &mut WebSocket<UnixStream>,
    delivery: &DeliveryContext<'_>,
    next_read_request_id: &mut u64,
) -> super::Result<()> {
    let request_id = take_request_id(next_read_request_id)?;
    let (thread, notifications) = read_turns(
        socket,
        delivery.thread_id,
        request_id,
        DELIVERY_TURNS_LIMIT,
        ItemsView::Full,
    )
    .map_err(|error| uncertain_request_error(error, "thread/turns/list"))?;
    if has_recorded_message(
        &thread,
        &notifications,
        delivery.turn_id,
        delivery.client_user_message_id,
        delivery.content,
        delivery.snapshot,
    ) {
        return Ok(());
    }
    if delivery.snapshot.baseline_available() {
        Err(not_delivered())
    } else {
        Err(DeliveryError::Unconfirmed(anyhow!(
            "Codex app-server turn ended without a matching client user message ID in thread history"
        )))
    }
}

fn read_turns(
    socket: &mut WebSocket<UnixStream>,
    thread_id: &str,
    request_id: u64,
    limit: u32,
    items_view: ItemsView,
) -> std::result::Result<(Value, Vec<Value>), RequestError> {
    socket
        .get_ref()
        .set_read_timeout(Some(super::RESPONSE_TIMEOUT))
        .context("failed to set Codex app-server thread/turns/list response timeout")
        .map_err(RequestError::Transport)?;
    let (response, notifications) = super::send_request_and_collect_notifications(
        socket,
        &thread_turns_list_request(thread_id, request_id, limit, items_view),
    )?;
    let turns = response.get("data").cloned().ok_or_else(|| {
        RequestError::Transport(anyhow!(
            "Codex app-server thread/turns/list response did not contain data"
        ))
    })?;
    Ok((json!({"turns": turns}), notifications))
}

fn take_request_id(next_request_id: &mut u64) -> super::Result<u64> {
    let request_id = *next_request_id;
    *next_request_id = next_request_id.checked_add(1).ok_or_else(|| {
        DeliveryError::Unconfirmed(anyhow!(
            "Codex app-server request ID space was exhausted while checking delivery"
        ))
    })?;
    Ok(request_id)
}

fn thread_resume_request(thread_id: &str) -> RpcRequest {
    thread_resume_request_with_id(thread_id, THREAD_RESUME_REQUEST_ID)
}

fn thread_resume_request_with_id(thread_id: &str, request_id: u64) -> RpcRequest {
    RpcRequest {
        id: request_id,
        method: "thread/resume",
        payload: json!({
            "id": request_id,
            "method": "thread/resume",
            "params": {"threadId": thread_id, "excludeTurns": true},
        }),
    }
}

fn thread_turns_list_request(
    thread_id: &str,
    request_id: u64,
    limit: u32,
    items_view: ItemsView,
) -> RpcRequest {
    RpcRequest {
        id: request_id,
        method: "thread/turns/list",
        payload: json!({
            "id": request_id,
            "method": "thread/turns/list",
            "params": {
                "threadId": thread_id,
                "limit": limit,
                "sortDirection": "desc",
                "itemsView": items_view.as_str(),
            },
        }),
    }
}

fn is_read_timeout(error: &tungstenite::Error) -> bool {
    matches!(
        error,
        tungstenite::Error::Io(error)
            if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)
    )
}

fn not_delivered() -> DeliveryError {
    DeliveryError::NotDelivered(anyhow!(
        "Codex app-server turn ended before a matching user message appeared in thread history"
    ))
}

fn start_request_error(error: RequestError) -> DeliveryError {
    match error {
        RequestError::Rejected(error) => DeliveryError::NotDelivered(anyhow::Error::new(error)),
        RequestError::Transport(error) => DeliveryError::Unconfirmed(error),
    }
}

fn uncertain_request_error(error: RequestError, method: &str) -> DeliveryError {
    DeliveryError::Unconfirmed(
        super::request_error_to_anyhow(error)
            .context(format!("could not confirm Codex delivery using {method}")),
    )
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use rstest::{fixture, rstest};
    use serde_json::json;
    use tungstenite::{Message, WebSocket, client};

    use super::super::RpcRejection;
    use super::super::THREAD_UNARCHIVE_REQUEST_ID;
    use super::super::TURN_START_REQUEST_ID;
    use super::super::test_support::{accept_with_read_timeout, join_server};
    use super::*;

    const THREAD_ID: &str = "thread-a";
    const TURN_ID: &str = "turn-a";
    const CLIENT_USER_MESSAGE_ID: &str = "message-a";
    const ARCHIVED_MESSAGE: &str =
        "session thread-a is archived. Run `codex unarchive thread-a` to unarchive it first.";

    fn unarchive_request_payload() -> Value {
        json!({
            "id": THREAD_UNARCHIVE_REQUEST_ID,
            "method": "thread/unarchive",
            "params": {"threadId": THREAD_ID},
        })
    }

    #[fixture]
    fn connected_sockets() -> anyhow::Result<(WebSocket<UnixStream>, WebSocket<UnixStream>)> {
        let (client_stream, server_stream) = UnixStream::pair()?;
        let server = std::thread::spawn(move || accept_with_read_timeout(server_stream));
        let (client_socket, _) = client("ws://localhost/rpc", client_stream)?;
        let server_socket = server
            .join()
            .map_err(|_| anyhow!("Codex app-server test thread panicked"))??;

        Ok((client_socket, server_socket))
    }

    fn read_request(socket: &mut WebSocket<UnixStream>) -> anyhow::Result<Value> {
        let Message::Text(request) = socket.read()? else {
            return Err(anyhow!("Codex app-server received a non-text request"));
        };
        Ok(serde_json::from_str(&request)?)
    }

    fn send_response(
        socket: &mut WebSocket<UnixStream>,
        request_id: u64,
        result: Value,
    ) -> anyhow::Result<()> {
        socket.send(Message::Text(
            json!({"id": request_id, "result": result})
                .to_string()
                .into(),
        ))?;
        Ok(())
    }

    fn send_error(
        socket: &mut WebSocket<UnixStream>,
        request_id: u64,
        code: i64,
        message: &str,
    ) -> anyhow::Result<()> {
        socket.send(Message::Text(
            json!({
                "id": request_id,
                "error": {"code": code, "message": message},
            })
            .to_string()
            .into(),
        ))?;
        Ok(())
    }

    fn thread_response(
        status: &str,
        client_user_message_id: Option<&str>,
        content: Option<&str>,
    ) -> Value {
        let items = if client_user_message_id.is_some() || content.is_some() {
            let mut item = json!({
                "type": "userMessage",
                "id": "item-a",
                "content": content
                    .map(|text| vec![json!({"type": "text", "text": text})])
                    .unwrap_or_default(),
            });
            if let Some(client_id) = client_user_message_id {
                item["clientId"] = json!(client_id);
            }
            vec![item]
        } else {
            Vec::new()
        };
        json!({
            "data": [{
                "id": TURN_ID,
                "status": status,
                "items": items,
            }],
            "nextCursor": null,
            "backwardsCursor": null,
        })
    }

    fn resume_response() -> Value {
        json!({"thread": {}})
    }

    fn start_and_subscribe_requests() -> Vec<Value> {
        vec![
            thread_turns_list_request_payload(PRE_TURN_TURNS_LIST_REQUEST_ID),
            json!({
                "id": TURN_START_REQUEST_ID,
                "method": "turn/start",
                "params": {
                    "threadId": THREAD_ID,
                    "clientUserMessageId": CLIENT_USER_MESSAGE_ID,
                    "input": [{
                        "type": "text",
                        "text": "hello there",
                        "textElements": [],
                    }],
                },
            }),
            json!({
                "id": THREAD_RESUME_REQUEST_ID,
                "method": "thread/resume",
                "params": {"threadId": THREAD_ID, "excludeTurns": true},
            }),
        ]
    }

    fn thread_turns_list_request_payload(request_id: u64) -> Value {
        thread_turns_list_request(THREAD_ID, request_id, DELIVERY_TURNS_LIMIT, ItemsView::Full)
            .payload
    }

    fn read_snapshot(socket: &mut WebSocket<UnixStream>, result: Value) -> anyhow::Result<Value> {
        let request = read_request(socket)?;
        send_response(socket, PRE_TURN_TURNS_LIST_REQUEST_ID, result)?;
        Ok(request)
    }

    fn read_empty_snapshot(socket: &mut WebSocket<UnixStream>) -> anyhow::Result<Value> {
        read_snapshot(socket, json!({"data": []}))
    }

    fn user_message_notification() -> Value {
        json!({
            "method": "item/started",
            "params": {
                "threadId": THREAD_ID,
                "turnId": TURN_ID,
                "item": {
                    "type": "userMessage",
                    "id": "item-a",
                    "content": [{"type": "text", "text": "hello there"}],
                },
            },
        })
    }

    fn result_text(result: super::super::Result<()>) -> std::result::Result<(), String> {
        result.map_err(|error| error.to_string())
    }

    fn result_classification(result: super::super::Result<()>) -> (&'static str, String) {
        match result {
            Ok(()) => ("delivered", String::new()),
            Err(error @ DeliveryError::NotDelivered(_)) => ("not_delivered", error.to_string()),
            Err(error @ DeliveryError::Unconfirmed(_)) => ("unconfirmed", error.to_string()),
        }
    }

    #[rstest]
    fn confirms_delivery_to_a_turn_resting_in_a_sleep(
        connected_sockets: anyhow::Result<(WebSocket<UnixStream>, WebSocket<UnixStream>)>,
    ) -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets?;
        let resting_turn = |user_message: Option<Value>| {
            let mut items = vec![json!({
                "type": "sleep",
                "id": "item-sleep",
                "durationMs": 1_800_000,
            })];
            items.extend(user_message);
            json!({"data": [{"id": TURN_ID, "status": "inProgress", "items": items}]})
        };
        let snapshot = resting_turn(None);
        let history = resting_turn(Some(json!({
            "type": "userMessage",
            "id": "item-a",
            "clientId": CLIENT_USER_MESSAGE_ID,
            "content": [{"type": "text", "text": "hello there"}],
        })));
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_snapshot(&mut socket, snapshot)?;
            let turn_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                TURN_START_REQUEST_ID,
                json!({"turn": {"id": TURN_ID, "status": "inProgress"}}),
            )?;
            let resume_request = read_request(&mut socket)?;
            send_response(&mut socket, THREAD_RESUME_REQUEST_ID, resume_response())?;
            let history_request = read_request(&mut socket)?;
            send_response(&mut socket, THREAD_TURNS_LIST_REQUEST_ID, history)?;
            Ok(vec![
                snapshot_request,
                turn_request,
                resume_request,
                history_request,
            ])
        });

        let result = result_text(send_and_confirm(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
        ));
        let requests = join_server(&client_socket, &result, server)?;
        let expected_requests = start_and_subscribe_requests()
            .into_iter()
            .chain(std::iter::once(thread_turns_list_request_payload(
                THREAD_TURNS_LIST_REQUEST_ID,
            )))
            .collect::<Vec<_>>();

        assert_eq!((result, requests), (Ok(()), expected_requests));
        Ok(())
    }

    #[test]
    fn confirms_delivery_when_matching_user_message_starts() -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets()?;
        let (notification_read_tx, notification_read_rx) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_empty_snapshot(&mut socket)?;
            let turn_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                TURN_START_REQUEST_ID,
                json!({"turn": {"id": TURN_ID, "status": "inProgress"}}),
            )?;
            let resume_request = read_request(&mut socket)?;
            send_response(&mut socket, THREAD_RESUME_REQUEST_ID, resume_response())?;
            let history_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                THREAD_TURNS_LIST_REQUEST_ID,
                json!({"data": []}),
            )?;
            socket.send(Message::Text(
                user_message_notification().to_string().into(),
            ))?;
            notification_read_rx.recv_timeout(Duration::from_secs(5))?;
            Ok(vec![
                snapshot_request,
                turn_request,
                resume_request,
                history_request,
            ])
        });

        let result = result_text(send_and_confirm_with_reader(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
            |socket| {
                let message = socket.read();
                if matches!(&message, Ok(Message::Text(_))) {
                    let _ = notification_read_tx.send(());
                }
                message
            },
        ));
        let requests = join_server(&client_socket, &result, server)?;
        let expected_requests = start_and_subscribe_requests()
            .into_iter()
            .chain(std::iter::once(thread_turns_list_request_payload(
                THREAD_TURNS_LIST_REQUEST_ID,
            )))
            .collect::<Vec<_>>();

        assert_eq!((result, requests), (Ok(()), expected_requests));
        Ok(())
    }

    #[rstest]
    fn confirms_delivery_after_interrupted_notification_read(
        connected_sockets: anyhow::Result<(WebSocket<UnixStream>, WebSocket<UnixStream>)>,
    ) -> anyhow::Result<()> {
        let (mut client_socket, _server_socket) = connected_sockets?;
        let snapshot = matching_user_message_snapshot(&json!({"turns": []}), "hello there");
        let delivery = DeliveryContext {
            thread_id: THREAD_ID,
            turn_id: TURN_ID,
            client_user_message_id: CLIENT_USER_MESSAGE_ID,
            content: "hello there",
            snapshot: &snapshot,
        };
        let mut messages = [
            Err(tungstenite::Error::Io(std::io::Error::from(
                std::io::ErrorKind::Interrupted,
            ))),
            Ok(Message::Text(
                user_message_notification().to_string().into(),
            )),
        ]
        .into_iter();
        let mut next_read_request_id = NEXT_THREAD_TURNS_LIST_REQUEST_ID;

        let actual = wait_for_delivery_with_reader(
            &mut client_socket,
            &delivery,
            &mut next_read_request_id,
            |_| {
                messages
                    .next()
                    .unwrap_or_else(|| Err(tungstenite::Error::ConnectionClosed))
            },
        );

        assert_eq!(result_text(actual), Ok(()));
        Ok(())
    }

    #[rstest]
    #[case::paginated(
        json!({"code": -32601, "message": "list_turns is not supported yet"}),
        None,
    )]
    #[case::legacy(json!({
        "code": -32600,
        "message": "thread thread-a is not materialized yet; includeTurns is unavailable before first user message",
    }), None)]
    #[case::not_materialized_yet(json!({
        "code": -32600,
        "message": "thread thread-a is not materialized yet; thread/turns/list is unavailable before first user message",
    }), None)]
    #[case::changed_message(json!({
        "code": -32000,
        "message": "thread history is temporarily unavailable",
    }), Some(CLIENT_USER_MESSAGE_ID))]
    fn proceeds_when_pre_turn_read_is_rejected(
        connected_sockets: anyhow::Result<(WebSocket<UnixStream>, WebSocket<UnixStream>)>,
        #[case] error: Value,
        #[case] client_user_message_id: Option<&'static str>,
    ) -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets?;
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_request(&mut socket)?;
            socket.send(Message::Text(
                json!({"id": PRE_TURN_TURNS_LIST_REQUEST_ID, "error": error})
                    .to_string()
                    .into(),
            ))?;
            let turn_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                TURN_START_REQUEST_ID,
                json!({"turn": {"id": TURN_ID, "status": "inProgress"}}),
            )?;
            let resume_request = read_request(&mut socket)?;
            send_response(&mut socket, THREAD_RESUME_REQUEST_ID, json!({"thread": {}}))?;
            let turns_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                THREAD_TURNS_LIST_REQUEST_ID,
                thread_response("inProgress", client_user_message_id, Some("hello there")),
            )?;
            Ok(vec![
                snapshot_request,
                turn_request,
                resume_request,
                turns_request,
            ])
        });

        let result = result_text(send_and_confirm(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
        ));
        let requests = join_server(&client_socket, &result, server)?;

        let expected_requests = start_and_subscribe_requests()
            .into_iter()
            .chain(std::iter::once(thread_turns_list_request_payload(
                THREAD_TURNS_LIST_REQUEST_ID,
            )))
            .collect::<Vec<_>>();
        assert_eq!((result, requests), (Ok(()), expected_requests));
        Ok(())
    }

    #[rstest]
    #[case::rejected_snapshot(-32000, "thread history is temporarily unavailable")]
    fn does_not_confirm_same_body_notification_after_rejected_pre_turn_read(
        connected_sockets: anyhow::Result<(WebSocket<UnixStream>, WebSocket<UnixStream>)>,
        #[case] rejection_code: i64,
        #[case] rejection_message: &'static str,
    ) -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets?;
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_request(&mut socket)?;
            send_error(
                &mut socket,
                PRE_TURN_TURNS_LIST_REQUEST_ID,
                rejection_code,
                rejection_message,
            )?;
            let turn_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                TURN_START_REQUEST_ID,
                json!({"turn": {"id": TURN_ID, "status": "inProgress"}}),
            )?;
            let resume_request = read_request(&mut socket)?;
            send_response(&mut socket, THREAD_RESUME_REQUEST_ID, resume_response())?;
            let history_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                THREAD_TURNS_LIST_REQUEST_ID,
                thread_response("inProgress", None, None),
            )?;
            let final_history_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                NEXT_THREAD_TURNS_LIST_REQUEST_ID,
                thread_response("interrupted", None, Some("hello there")),
            )?;
            Ok(vec![
                snapshot_request,
                turn_request,
                resume_request,
                history_request,
                final_history_request,
            ])
        });
        let mut notifications = [
            Ok(Message::Text(
                user_message_notification().to_string().into(),
            )),
            Ok(Message::Text(
                json!({
                    "method": "turn/completed",
                    "params": {
                        "threadId": THREAD_ID,
                        "turn": {"id": TURN_ID, "status": "interrupted", "items": []},
                    },
                })
                .to_string()
                .into(),
            )),
        ]
        .into_iter();

        let result = result_text(send_and_confirm_with_reader(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
            |_| {
                notifications
                    .next()
                    .unwrap_or(Err(tungstenite::Error::ConnectionClosed))
            },
        ));
        let requests = join_server(&client_socket, &result, server)?;
        let expected_requests = start_and_subscribe_requests()
            .into_iter()
            .chain([
                thread_turns_list_request_payload(THREAD_TURNS_LIST_REQUEST_ID),
                thread_turns_list_request_payload(NEXT_THREAD_TURNS_LIST_REQUEST_ID),
            ])
            .collect::<Vec<_>>();

        assert_eq!(
            (result, requests),
            (
                Err("Codex app-server delivery is unconfirmed: Codex app-server turn ended without a matching client user message ID in thread history".to_string()),
                expected_requests,
            ),
        );
        Ok(())
    }

    #[rstest]
    #[case::exact_rejection(-32600, "thread not found: thread-a", true)]
    #[case::wrong_code(-32601, "thread not found: thread-a", false)]
    #[case::wrong_thread(-32600, "thread not found: thread-b", false)]
    #[case::extra_message_text(-32600, "thread not found: thread-a; retry", false)]
    fn recognizes_only_exact_unloaded_thread_rejection(
        #[case] code: i64,
        #[case] message: &str,
        #[case] expected: bool,
    ) {
        let error = RequestError::Rejected(RpcRejection::new(
            "turn/start",
            &json!({"code": code, "message": message}),
        ));

        assert_eq!(is_unloaded_thread_rejection(&error, THREAD_ID), expected);
    }

    #[rstest]
    #[case::missing_rollout(-32600, "no rollout found for thread id thread-a")]
    #[case::empty_rollout(
        -32603,
        "failed to read thread: thread-store internal error: failed to read session metadata /session/rollout-thread-a.jsonl: rollout at /session/rollout-thread-a.jsonl is empty",
    )]
    fn retries_resume_after_retryable_rollout_rejection_and_confirms_delivery(
        connected_sockets: anyhow::Result<(WebSocket<UnixStream>, WebSocket<UnixStream>)>,
        #[case] code: i64,
        #[case] message: &'static str,
    ) -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets?;
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_empty_snapshot(&mut socket)?;
            let turn_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                TURN_START_REQUEST_ID,
                json!({"turn": {"id": TURN_ID, "status": "inProgress"}}),
            )?;
            let first_resume_request = read_request(&mut socket)?;
            send_error(&mut socket, THREAD_RESUME_REQUEST_ID, code, message)?;
            let retry_resume_request = read_request(&mut socket)?;
            send_response(&mut socket, THREAD_RESUME_REQUEST_ID, resume_response())?;
            socket.send(Message::Text(
                user_message_notification().to_string().into(),
            ))?;
            let history_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                THREAD_TURNS_LIST_REQUEST_ID,
                thread_response("inProgress", None, None),
            )?;
            Ok(vec![
                snapshot_request,
                turn_request,
                first_resume_request,
                retry_resume_request,
                history_request,
            ])
        });

        let result = result_text(send_and_confirm_with_retry_timing(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
            ResumeRetryTiming {
                timeout: Duration::from_secs(3),
                interval: Duration::from_millis(5),
            },
            |socket| socket.read(),
        ));
        let requests = join_server(&client_socket, &result, server)?;
        let expected_requests = start_and_subscribe_requests()
            .into_iter()
            .chain([
                thread_resume_request(THREAD_ID).payload,
                thread_turns_list_request_payload(THREAD_TURNS_LIST_REQUEST_ID),
            ])
            .collect::<Vec<_>>();

        assert_eq!((result, requests), (Ok(()), expected_requests));
        Ok(())
    }

    #[rstest]
    #[case::wrong_code(-32601, "no rollout found for thread id thread-a")]
    #[case::extra_message_text(-32600, "no rollout found for thread id thread-a; retry")]
    #[case::unrelated_internal_error(-32603, "thread store is unavailable")]
    #[case::empty_rollout_for_another_thread(
        -32603,
        "failed to read thread: thread-store internal error: failed to read session metadata /session/rollout-thread-b.jsonl: rollout at /session/rollout-thread-b.jsonl is empty",
    )]
    fn does_not_retry_other_resume_rejections(
        connected_sockets: anyhow::Result<(WebSocket<UnixStream>, WebSocket<UnixStream>)>,
        #[case] code: i64,
        #[case] message: &'static str,
    ) -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets?;
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_empty_snapshot(&mut socket)?;
            let turn_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                TURN_START_REQUEST_ID,
                json!({"turn": {"id": TURN_ID, "status": "inProgress"}}),
            )?;
            let resume_request = read_request(&mut socket)?;
            send_error(&mut socket, THREAD_RESUME_REQUEST_ID, code, message)?;
            Ok(vec![snapshot_request, turn_request, resume_request])
        });

        let result = result_text(send_and_confirm_with_retry_timing(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
            ResumeRetryTiming {
                timeout: Duration::from_secs(3),
                interval: Duration::from_millis(2),
            },
            |socket| socket.read(),
        ));
        let requests = join_server(&client_socket, &result, server)?;
        let expected_error = format!(
            "Codex app-server delivery is unconfirmed: could not confirm Codex delivery using thread/resume: Codex app-server `thread/resume` failed: {message} (code {code})"
        );

        assert_eq!(
            (result, requests),
            (Err(expected_error), start_and_subscribe_requests()),
        );
        Ok(())
    }

    #[rstest]
    fn returns_last_rollout_rejection_when_retry_would_exceed_deadline(
        connected_sockets: anyhow::Result<(WebSocket<UnixStream>, WebSocket<UnixStream>)>,
    ) -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets?;
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_empty_snapshot(&mut socket)?;
            let turn_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                TURN_START_REQUEST_ID,
                json!({"turn": {"id": TURN_ID, "status": "inProgress"}}),
            )?;
            let resume_request = read_request(&mut socket)?;
            send_error(
                &mut socket,
                THREAD_RESUME_REQUEST_ID,
                -32600,
                "no rollout found for thread id thread-a",
            )?;
            Ok(vec![snapshot_request, turn_request, resume_request])
        });

        let result = result_text(send_and_confirm_with_retry_timing(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
            ResumeRetryTiming {
                timeout: Duration::from_secs(3),
                interval: Duration::from_secs(10),
            },
            |socket| socket.read(),
        ));
        let requests = join_server(&client_socket, &result, server)?;

        assert_eq!(
            (result, requests),
            (
                Err("Codex app-server delivery is unconfirmed: could not confirm Codex delivery using thread/resume: Codex app-server `thread/resume` failed: no rollout found for thread id thread-a (code -32600)".to_string()),
                start_and_subscribe_requests(),
            ),
        );
        Ok(())
    }

    #[rstest]
    fn remains_unconfirmed_when_final_resume_request_gets_no_response(
        connected_sockets: anyhow::Result<(WebSocket<UnixStream>, WebSocket<UnixStream>)>,
    ) -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets?;
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_empty_snapshot(&mut socket)?;
            let turn_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                TURN_START_REQUEST_ID,
                json!({"turn": {"id": TURN_ID, "status": "inProgress"}}),
            )?;
            let first_resume_request = read_request(&mut socket)?;
            send_error(
                &mut socket,
                THREAD_RESUME_REQUEST_ID,
                -32600,
                "no rollout found for thread id thread-a",
            )?;
            let second_resume_request = read_request(&mut socket)?;
            send_error(
                &mut socket,
                THREAD_RESUME_REQUEST_ID,
                -32600,
                "no rollout found for thread id thread-a",
            )?;
            let final_resume_request = read_request(&mut socket)?;
            let _ = socket.read();
            Ok(vec![
                snapshot_request,
                turn_request,
                first_resume_request,
                second_resume_request,
                final_resume_request,
            ])
        });

        let result = result_text(send_and_confirm_with_retry_timing(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
            ResumeRetryTiming {
                timeout: Duration::from_secs(2),
                interval: Duration::from_millis(5),
            },
            |socket| socket.read(),
        ));
        let requests = join_server(&client_socket, &result, server)?;
        let expected_requests = start_and_subscribe_requests()
            .into_iter()
            .chain([
                thread_resume_request(THREAD_ID).payload,
                thread_resume_request(THREAD_ID).payload,
            ])
            .collect::<Vec<_>>();

        assert_eq!(
            (result, requests),
            (
                Err("Codex app-server delivery is unconfirmed: could not confirm Codex delivery using thread/resume: Codex app-server `thread/resume` request timed out".to_string()),
                expected_requests,
            ),
        );
        Ok(())
    }

    #[rstest]
    fn resumes_unloaded_thread_and_retries_once_with_the_same_message_id(
        connected_sockets: anyhow::Result<(WebSocket<UnixStream>, WebSocket<UnixStream>)>,
    ) -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets?;
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_empty_snapshot(&mut socket)?;
            let first_turn_request = read_request(&mut socket)?;
            send_error(
                &mut socket,
                TURN_START_REQUEST_ID,
                -32600,
                "thread not found: thread-a",
            )?;
            let recovery_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                RECOVERY_THREAD_RESUME_REQUEST_ID,
                resume_response(),
            )?;
            let retry_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                RETRY_TURN_START_REQUEST_ID,
                json!({"turn": {"id": TURN_ID, "status": "inProgress"}}),
            )?;
            let turn_resume_request = read_request(&mut socket)?;
            send_response(&mut socket, THREAD_RESUME_REQUEST_ID, json!({"thread": {}}))?;
            let turns_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                THREAD_TURNS_LIST_REQUEST_ID,
                thread_response(
                    "inProgress",
                    Some(CLIENT_USER_MESSAGE_ID),
                    Some("hello there"),
                ),
            )?;
            Ok(vec![
                snapshot_request,
                first_turn_request,
                recovery_request,
                retry_request,
                turn_resume_request,
                turns_request,
            ])
        });

        let result = result_text(send_and_confirm(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
        ));
        let requests = join_server(&client_socket, &result, server)?;
        let expected_requests = vec![
            thread_turns_list_request_payload(PRE_TURN_TURNS_LIST_REQUEST_ID),
            super::super::turn_start_request(
                THREAD_ID,
                "hello there",
                None,
                CLIENT_USER_MESSAGE_ID,
            )
            .payload,
            thread_resume_request_with_id(THREAD_ID, RECOVERY_THREAD_RESUME_REQUEST_ID).payload,
            super::super::turn_start_request_with_id(
                RETRY_TURN_START_REQUEST_ID,
                THREAD_ID,
                "hello there",
                None,
                CLIENT_USER_MESSAGE_ID,
            )
            .payload,
            thread_resume_request(THREAD_ID).payload,
            thread_turns_list_request_payload(THREAD_TURNS_LIST_REQUEST_ID),
        ];

        assert_eq!((result, requests), (Ok(()), expected_requests));
        Ok(())
    }

    #[rstest]
    fn confirms_recovered_delivery_from_a_later_history_read(
        connected_sockets: anyhow::Result<(WebSocket<UnixStream>, WebSocket<UnixStream>)>,
    ) -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets?;
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_empty_snapshot(&mut socket)?;
            let first_turn_request = read_request(&mut socket)?;
            send_error(
                &mut socket,
                TURN_START_REQUEST_ID,
                -32600,
                "thread not found: thread-a",
            )?;
            let recovery_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                RECOVERY_THREAD_RESUME_REQUEST_ID,
                resume_response(),
            )?;
            let retry_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                RETRY_TURN_START_REQUEST_ID,
                json!({"turn": {"id": TURN_ID, "status": "inProgress"}}),
            )?;
            let turn_resume_request = read_request(&mut socket)?;
            send_response(&mut socket, THREAD_RESUME_REQUEST_ID, resume_response())?;
            let initial_history_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                THREAD_TURNS_LIST_REQUEST_ID,
                thread_response("inProgress", None, None),
            )?;
            let delayed_history_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                RETRY_TURN_START_REQUEST_ID + 1,
                thread_response(
                    "inProgress",
                    Some(CLIENT_USER_MESSAGE_ID),
                    Some("hello there"),
                ),
            )?;
            Ok(vec![
                snapshot_request,
                first_turn_request,
                recovery_request,
                retry_request,
                turn_resume_request,
                initial_history_request,
                delayed_history_request,
            ])
        });

        let result = result_text(send_and_confirm_with_reader(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
            |_| {
                Err(tungstenite::Error::Io(std::io::Error::from(
                    ErrorKind::WouldBlock,
                )))
            },
        ));
        let requests = join_server(&client_socket, &result, server)?;
        let expected_requests = vec![
            thread_turns_list_request_payload(PRE_TURN_TURNS_LIST_REQUEST_ID),
            super::super::turn_start_request(
                THREAD_ID,
                "hello there",
                None,
                CLIENT_USER_MESSAGE_ID,
            )
            .payload,
            thread_resume_request_with_id(THREAD_ID, RECOVERY_THREAD_RESUME_REQUEST_ID).payload,
            super::super::turn_start_request_with_id(
                RETRY_TURN_START_REQUEST_ID,
                THREAD_ID,
                "hello there",
                None,
                CLIENT_USER_MESSAGE_ID,
            )
            .payload,
            thread_resume_request(THREAD_ID).payload,
            thread_turns_list_request_payload(THREAD_TURNS_LIST_REQUEST_ID),
            thread_turns_list_request_payload(RETRY_TURN_START_REQUEST_ID + 1),
        ];

        assert_eq!((result, requests), (Ok(()), expected_requests));
        Ok(())
    }

    #[rstest]
    fn does_not_retry_when_unloaded_thread_cannot_be_resumed(
        connected_sockets: anyhow::Result<(WebSocket<UnixStream>, WebSocket<UnixStream>)>,
    ) -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets?;
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_empty_snapshot(&mut socket)?;
            let turn_request = read_request(&mut socket)?;
            send_error(
                &mut socket,
                TURN_START_REQUEST_ID,
                -32600,
                "thread not found: thread-a",
            )?;
            let recovery_request = read_request(&mut socket)?;
            send_error(
                &mut socket,
                RECOVERY_THREAD_RESUME_REQUEST_ID,
                -32000,
                "resume rejected",
            )?;
            Ok(vec![snapshot_request, turn_request, recovery_request])
        });

        let result = result_classification(send_and_confirm(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
        ));
        let requests = join_server(&client_socket, &Err(result.1.clone()), server)?;
        let expected_requests = vec![
            thread_turns_list_request_payload(PRE_TURN_TURNS_LIST_REQUEST_ID),
            super::super::turn_start_request(
                THREAD_ID,
                "hello there",
                None,
                CLIENT_USER_MESSAGE_ID,
            )
            .payload,
            thread_resume_request_with_id(THREAD_ID, RECOVERY_THREAD_RESUME_REQUEST_ID).payload,
        ];

        assert_eq!(
            (result, requests),
            (
                (
                    "not_delivered",
                    "Codex app-server did not deliver the message: could not resume Codex thread after it was not loaded: Codex app-server `thread/resume` failed: resume rejected (code -32000)".to_string(),
                ),
                expected_requests,
            ),
        );
        Ok(())
    }

    #[rstest]
    fn unarchives_an_archived_thread_before_resuming_it_again(
        connected_sockets: anyhow::Result<(WebSocket<UnixStream>, WebSocket<UnixStream>)>,
    ) -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets?;
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_empty_snapshot(&mut socket)?;
            let first_turn_request = read_request(&mut socket)?;
            send_error(
                &mut socket,
                TURN_START_REQUEST_ID,
                -32600,
                "thread not found: thread-a",
            )?;
            let refused_resume_request = read_request(&mut socket)?;
            send_error(
                &mut socket,
                RECOVERY_THREAD_RESUME_REQUEST_ID,
                -32600,
                ARCHIVED_MESSAGE,
            )?;
            let unarchive_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                THREAD_UNARCHIVE_REQUEST_ID,
                json!({"thread": {}}),
            )?;
            let recovery_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                RECOVERY_THREAD_RESUME_REQUEST_ID,
                resume_response(),
            )?;
            let retry_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                RETRY_TURN_START_REQUEST_ID,
                json!({"turn": {"id": TURN_ID, "status": "inProgress"}}),
            )?;
            let turn_resume_request = read_request(&mut socket)?;
            send_response(&mut socket, THREAD_RESUME_REQUEST_ID, json!({"thread": {}}))?;
            let turns_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                THREAD_TURNS_LIST_REQUEST_ID,
                thread_response(
                    "inProgress",
                    Some(CLIENT_USER_MESSAGE_ID),
                    Some("hello there"),
                ),
            )?;
            Ok(vec![
                snapshot_request,
                first_turn_request,
                refused_resume_request,
                unarchive_request,
                recovery_request,
                retry_request,
                turn_resume_request,
                turns_request,
            ])
        });

        let result = result_text(send_and_confirm(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
        ));
        let requests = join_server(&client_socket, &result, server)?;
        let recovery =
            thread_resume_request_with_id(THREAD_ID, RECOVERY_THREAD_RESUME_REQUEST_ID).payload;
        let expected_requests = vec![
            thread_turns_list_request_payload(PRE_TURN_TURNS_LIST_REQUEST_ID),
            super::super::turn_start_request(
                THREAD_ID,
                "hello there",
                None,
                CLIENT_USER_MESSAGE_ID,
            )
            .payload,
            recovery.clone(),
            unarchive_request_payload(),
            recovery,
            super::super::turn_start_request_with_id(
                RETRY_TURN_START_REQUEST_ID,
                THREAD_ID,
                "hello there",
                None,
                CLIENT_USER_MESSAGE_ID,
            )
            .payload,
            thread_resume_request(THREAD_ID).payload,
            thread_turns_list_request_payload(THREAD_TURNS_LIST_REQUEST_ID),
        ];

        assert_eq!((result, requests), (Ok(()), expected_requests));
        Ok(())
    }

    #[rstest]
    fn reports_not_delivered_when_an_archived_thread_cannot_be_unarchived(
        connected_sockets: anyhow::Result<(WebSocket<UnixStream>, WebSocket<UnixStream>)>,
    ) -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets?;
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_empty_snapshot(&mut socket)?;
            let turn_request = read_request(&mut socket)?;
            send_error(
                &mut socket,
                TURN_START_REQUEST_ID,
                -32600,
                "thread not found: thread-a",
            )?;
            let recovery_request = read_request(&mut socket)?;
            send_error(
                &mut socket,
                RECOVERY_THREAD_RESUME_REQUEST_ID,
                -32600,
                ARCHIVED_MESSAGE,
            )?;
            let unarchive_request = read_request(&mut socket)?;
            send_error(
                &mut socket,
                THREAD_UNARCHIVE_REQUEST_ID,
                -32000,
                "unarchive rejected",
            )?;
            Ok(vec![
                snapshot_request,
                turn_request,
                recovery_request,
                unarchive_request,
            ])
        });

        let result = result_classification(send_and_confirm(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
        ));
        let requests = join_server(&client_socket, &Err(result.1.clone()), server)?;
        let expected_requests = vec![
            thread_turns_list_request_payload(PRE_TURN_TURNS_LIST_REQUEST_ID),
            super::super::turn_start_request(
                THREAD_ID,
                "hello there",
                None,
                CLIENT_USER_MESSAGE_ID,
            )
            .payload,
            thread_resume_request_with_id(THREAD_ID, RECOVERY_THREAD_RESUME_REQUEST_ID).payload,
            unarchive_request_payload(),
        ];

        assert_eq!(
            (result, requests),
            (
                (
                    "not_delivered",
                    "Codex app-server did not deliver the message: could not resume Codex thread after it was not loaded: Codex app-server `thread/unarchive` failed: unarchive rejected (code -32000)".to_string(),
                ),
                expected_requests,
            ),
        );
        Ok(())
    }

    #[rstest]
    fn does_not_retry_when_retried_turn_start_is_rejected(
        connected_sockets: anyhow::Result<(WebSocket<UnixStream>, WebSocket<UnixStream>)>,
    ) -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets?;
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_empty_snapshot(&mut socket)?;
            let first_turn_request = read_request(&mut socket)?;
            send_error(
                &mut socket,
                TURN_START_REQUEST_ID,
                -32600,
                "thread not found: thread-a",
            )?;
            let recovery_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                RECOVERY_THREAD_RESUME_REQUEST_ID,
                resume_response(),
            )?;
            let retry_request = read_request(&mut socket)?;
            send_error(
                &mut socket,
                RETRY_TURN_START_REQUEST_ID,
                -32600,
                "retry rejected",
            )?;
            Ok(vec![
                snapshot_request,
                first_turn_request,
                recovery_request,
                retry_request,
            ])
        });

        let result = result_classification(send_and_confirm(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
        ));
        let requests = join_server(&client_socket, &Err(result.1.clone()), server)?;
        let expected_requests = vec![
            thread_turns_list_request_payload(PRE_TURN_TURNS_LIST_REQUEST_ID),
            super::super::turn_start_request(
                THREAD_ID,
                "hello there",
                None,
                CLIENT_USER_MESSAGE_ID,
            )
            .payload,
            thread_resume_request_with_id(THREAD_ID, RECOVERY_THREAD_RESUME_REQUEST_ID).payload,
            super::super::turn_start_request_with_id(
                RETRY_TURN_START_REQUEST_ID,
                THREAD_ID,
                "hello there",
                None,
                CLIENT_USER_MESSAGE_ID,
            )
            .payload,
        ];

        assert_eq!(
            (result, requests),
            (
                (
                    "not_delivered",
                    "Codex app-server did not deliver the message: Codex app-server `turn/start` failed: retry rejected (code -32600)".to_string(),
                ),
                expected_requests,
            ),
        );
        Ok(())
    }

    #[rstest]
    #[case::initial_start(false)]
    #[case::retry_start(true)]
    fn turn_start_disconnect_is_unconfirmed_without_an_extra_retry(
        connected_sockets: anyhow::Result<(WebSocket<UnixStream>, WebSocket<UnixStream>)>,
        #[case] disconnect_on_retry: bool,
    ) -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets?;
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_empty_snapshot(&mut socket)?;
            let first_turn_request = read_request(&mut socket)?;
            let mut requests = vec![snapshot_request, first_turn_request];
            if disconnect_on_retry {
                send_error(
                    &mut socket,
                    TURN_START_REQUEST_ID,
                    -32600,
                    "thread not found: thread-a",
                )?;
                requests.push(read_request(&mut socket)?);
                send_response(
                    &mut socket,
                    RECOVERY_THREAD_RESUME_REQUEST_ID,
                    resume_response(),
                )?;
                requests.push(read_request(&mut socket)?);
            }
            socket.send(Message::Close(None))?;
            Ok(requests)
        });

        let result = result_classification(send_and_confirm(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
        ));
        let requests = join_server(&client_socket, &Err(result.1.clone()), server)?;
        let mut expected_requests = vec![
            thread_turns_list_request_payload(PRE_TURN_TURNS_LIST_REQUEST_ID),
            super::super::turn_start_request(
                THREAD_ID,
                "hello there",
                None,
                CLIENT_USER_MESSAGE_ID,
            )
            .payload,
        ];
        if disconnect_on_retry {
            expected_requests.extend([
                thread_resume_request_with_id(THREAD_ID, RECOVERY_THREAD_RESUME_REQUEST_ID).payload,
                super::super::turn_start_request_with_id(
                    RETRY_TURN_START_REQUEST_ID,
                    THREAD_ID,
                    "hello there",
                    None,
                    CLIENT_USER_MESSAGE_ID,
                )
                .payload,
            ]);
        }

        assert_eq!(
            (result, requests),
            (
                (
                    "unconfirmed",
                    "Codex app-server delivery is unconfirmed: Codex app-server closed during `turn/start`: None".to_string(),
                ),
                expected_requests,
            ),
        );
        Ok(())
    }

    #[test]
    fn reports_not_delivered_when_pre_turn_turns_response_has_no_data() -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets()?;
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_snapshot(&mut socket, json!({"unavailable": true}))?;
            Ok(vec![snapshot_request])
        });

        let result = result_text(send_and_confirm(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
        ));
        let requests = join_server(&client_socket, &result, server)?;

        assert_eq!(
            (result, requests),
            (
                Err("Codex app-server did not deliver the message: could not read Codex thread before starting the turn: Codex app-server thread/turns/list response did not contain data".to_string()),
                vec![thread_turns_list_request_payload(PRE_TURN_TURNS_LIST_REQUEST_ID)],
            ),
        );
        Ok(())
    }

    #[rstest]
    #[case::interrupted("interrupted")]
    #[case::completed("completed")]
    fn reports_not_delivered_after_terminal_history_omits_message(
        connected_sockets: anyhow::Result<(WebSocket<UnixStream>, WebSocket<UnixStream>)>,
        #[case] status: &str,
    ) -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets?;
        let status = status.to_string();
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_empty_snapshot(&mut socket)?;
            let turn_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                TURN_START_REQUEST_ID,
                json!({"turn": {"id": TURN_ID, "status": "inProgress"}}),
            )?;
            let resume_request = read_request(&mut socket)?;
            send_response(&mut socket, THREAD_RESUME_REQUEST_ID, resume_response())?;
            let history_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                THREAD_TURNS_LIST_REQUEST_ID,
                thread_response(&status, None, None),
            )?;
            let final_history_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                NEXT_THREAD_TURNS_LIST_REQUEST_ID,
                thread_response(&status, None, None),
            )?;
            Ok(vec![
                snapshot_request,
                turn_request,
                resume_request,
                history_request,
                final_history_request,
            ])
        });

        let result = result_text(send_and_confirm(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
        ));
        let requests = join_server(&client_socket, &result, server)?;
        let expected_requests = start_and_subscribe_requests()
            .into_iter()
            .chain([
                thread_turns_list_request_payload(THREAD_TURNS_LIST_REQUEST_ID),
                thread_turns_list_request_payload(NEXT_THREAD_TURNS_LIST_REQUEST_ID),
            ])
            .collect::<Vec<_>>();

        assert_eq!(
            (result, requests),
            (
                Err("Codex app-server did not deliver the message: Codex app-server turn ended before a matching user message appeared in thread history".to_string()),
                expected_requests,
            ),
        );
        Ok(())
    }

    #[rstest]
    #[case::client_id(Some(CLIENT_USER_MESSAGE_ID), None)]
    #[case::matching_body(None, Some("hello there"))]
    fn confirms_delivery_from_turns_list_after_resume(
        connected_sockets: anyhow::Result<(WebSocket<UnixStream>, WebSocket<UnixStream>)>,
        #[case] client_user_message_id: Option<&str>,
        #[case] content: Option<&str>,
    ) -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets?;
        let client_user_message_id = client_user_message_id.map(str::to_owned);
        let content = content.map(str::to_owned);
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_empty_snapshot(&mut socket)?;
            let turn_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                TURN_START_REQUEST_ID,
                json!({"turn": {"id": TURN_ID, "status": "inProgress"}}),
            )?;
            let resume_request = read_request(&mut socket)?;
            send_response(&mut socket, THREAD_RESUME_REQUEST_ID, resume_response())?;
            let turns_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                THREAD_TURNS_LIST_REQUEST_ID,
                thread_response(
                    "inProgress",
                    client_user_message_id.as_deref(),
                    content.as_deref(),
                ),
            )?;
            Ok(vec![
                snapshot_request,
                turn_request,
                resume_request,
                turns_request,
            ])
        });

        let result = result_text(send_and_confirm(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
        ));
        let requests = join_server(&client_socket, &result, server)?;

        let expected_requests = start_and_subscribe_requests()
            .into_iter()
            .chain(std::iter::once(thread_turns_list_request_payload(
                THREAD_TURNS_LIST_REQUEST_ID,
            )))
            .collect::<Vec<_>>();
        assert_eq!((result, requests), (Ok(()), expected_requests));
        Ok(())
    }

    #[test]
    fn confirms_history_after_turn_completed_notification() -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets()?;
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_empty_snapshot(&mut socket)?;
            let turn_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                TURN_START_REQUEST_ID,
                json!({"turn": {"id": TURN_ID, "status": "inProgress"}}),
            )?;
            let resume_request = read_request(&mut socket)?;
            send_response(&mut socket, THREAD_RESUME_REQUEST_ID, resume_response())?;
            let history_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                THREAD_TURNS_LIST_REQUEST_ID,
                thread_response("inProgress", None, None),
            )?;
            socket.send(Message::Text(
                json!({
                    "method": "turn/completed",
                    "params": {
                        "threadId": THREAD_ID,
                        "turn": {
                            "id": TURN_ID,
                            "status": "interrupted",
                            "items": [],
                        },
                    },
                })
                .to_string()
                .into(),
            ))?;
            let final_history_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                NEXT_THREAD_TURNS_LIST_REQUEST_ID,
                thread_response("inProgress", None, None),
            )?;
            Ok(vec![
                snapshot_request,
                turn_request,
                resume_request,
                history_request,
                final_history_request,
            ])
        });

        let result = result_text(send_and_confirm(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
        ));
        let requests = join_server(&client_socket, &result, server)?;
        let expected_requests = start_and_subscribe_requests()
            .into_iter()
            .chain([
                thread_turns_list_request_payload(THREAD_TURNS_LIST_REQUEST_ID),
                thread_turns_list_request_payload(NEXT_THREAD_TURNS_LIST_REQUEST_ID),
            ])
            .collect::<Vec<_>>();

        assert_eq!(
            (result, requests),
            (
                Err("Codex app-server did not deliver the message: Codex app-server turn ended before a matching user message appeared in thread history".to_string()),
                expected_requests,
            ),
        );
        Ok(())
    }

    #[test]
    fn does_not_queue_when_final_history_contains_the_message() -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets()?;
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_empty_snapshot(&mut socket)?;
            let turn_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                TURN_START_REQUEST_ID,
                json!({"turn": {"id": TURN_ID, "status": "inProgress"}}),
            )?;
            let resume_request = read_request(&mut socket)?;
            send_response(&mut socket, THREAD_RESUME_REQUEST_ID, resume_response())?;
            let history_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                THREAD_TURNS_LIST_REQUEST_ID,
                thread_response("inProgress", None, None),
            )?;
            socket.send(Message::Text(
                json!({
                    "method": "turn/completed",
                    "params": {
                        "threadId": THREAD_ID,
                        "turn": {
                            "id": TURN_ID,
                            "status": "interrupted",
                            "items": [],
                        },
                    },
                })
                .to_string()
                .into(),
            ))?;
            let final_history_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                NEXT_THREAD_TURNS_LIST_REQUEST_ID,
                thread_response("interrupted", None, Some("hello there")),
            )?;
            Ok(vec![
                snapshot_request,
                turn_request,
                resume_request,
                history_request,
                final_history_request,
            ])
        });

        let result = result_text(send_and_confirm(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
        ));
        let requests = join_server(&client_socket, &result, server)?;
        let expected_requests = start_and_subscribe_requests()
            .into_iter()
            .chain([
                thread_turns_list_request_payload(THREAD_TURNS_LIST_REQUEST_ID),
                thread_turns_list_request_payload(NEXT_THREAD_TURNS_LIST_REQUEST_ID),
            ])
            .collect::<Vec<_>>();

        assert_eq!((result, requests), (Ok(()), expected_requests));
        Ok(())
    }

    #[rstest]
    #[case::snapshot_available(
        false,
        "Codex app-server did not deliver the message: Codex app-server turn ended before a matching user message appeared in thread history"
    )]
    #[case::snapshot_rejected(
        true,
        "Codex app-server delivery is unconfirmed: Codex app-server turn ended without a matching client user message ID in thread history"
    )]
    fn ignores_same_body_message_without_a_new_client_id(
        #[case] reject_snapshot: bool,
        #[case] expected_result: &str,
    ) -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets()?;
        let prior_message = json!({
            "data": [{
                "id": TURN_ID,
                "status": "inProgress",
                "items": [{
                    "type": "userMessage",
                    "id": "item-old",
                    "content": [{"type": "text", "text": "hello there"}],
                }],
            }],
        });
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_request(&mut socket)?;
            if reject_snapshot {
                send_error(
                    &mut socket,
                    PRE_TURN_TURNS_LIST_REQUEST_ID,
                    -32000,
                    "thread history is temporarily unavailable",
                )?;
            } else {
                send_response(&mut socket, PRE_TURN_TURNS_LIST_REQUEST_ID, prior_message)?;
            }
            let turn_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                TURN_START_REQUEST_ID,
                json!({"turn": {"id": TURN_ID, "status": "inProgress"}}),
            )?;
            let resume_request = read_request(&mut socket)?;
            socket.send(Message::Text(
                json!({
                    "method": "turn/completed",
                    "params": {
                        "threadId": THREAD_ID,
                        "turn": {"id": TURN_ID, "status": "interrupted", "items": []},
                    },
                })
                .to_string()
                .into(),
            ))?;
            send_response(&mut socket, THREAD_RESUME_REQUEST_ID, resume_response())?;
            let history_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                THREAD_TURNS_LIST_REQUEST_ID,
                thread_response("interrupted", None, Some("hello there")),
            )?;
            let final_history_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                NEXT_THREAD_TURNS_LIST_REQUEST_ID,
                thread_response("interrupted", None, Some("hello there")),
            )?;
            Ok(vec![
                snapshot_request,
                turn_request,
                resume_request,
                history_request,
                final_history_request,
            ])
        });

        let result = result_text(send_and_confirm(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
        ));
        let requests = join_server(&client_socket, &result, server)?;
        let expected_requests = start_and_subscribe_requests()
            .into_iter()
            .chain([
                thread_turns_list_request_payload(THREAD_TURNS_LIST_REQUEST_ID),
                thread_turns_list_request_payload(NEXT_THREAD_TURNS_LIST_REQUEST_ID),
            ])
            .collect::<Vec<_>>();

        assert_eq!(
            (result, requests),
            (Err(expected_result.to_string()), expected_requests,),
        );
        Ok(())
    }

    #[test]
    fn polls_thread_history_after_a_read_timeout() -> anyhow::Result<()> {
        let (mut client_socket, server_socket) = connected_sockets()?;
        let server = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let mut socket = server_socket;
            let snapshot_request = read_empty_snapshot(&mut socket)?;
            let turn_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                TURN_START_REQUEST_ID,
                json!({"turn": {"id": TURN_ID, "status": "inProgress"}}),
            )?;
            let resume_request = read_request(&mut socket)?;
            send_response(&mut socket, THREAD_RESUME_REQUEST_ID, resume_response())?;
            let history_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                THREAD_TURNS_LIST_REQUEST_ID,
                thread_response("inProgress", None, None),
            )?;
            let polled_history_request = read_request(&mut socket)?;
            send_response(
                &mut socket,
                NEXT_THREAD_TURNS_LIST_REQUEST_ID,
                thread_response("inProgress", None, Some("hello there")),
            )?;
            Ok(vec![
                snapshot_request,
                turn_request,
                resume_request,
                history_request,
                polled_history_request,
            ])
        });

        let mut should_timeout = true;
        let mut poll_timeout = None;
        let result = result_text(send_and_confirm_with_reader(
            &mut client_socket,
            THREAD_ID,
            "hello there",
            None,
            CLIENT_USER_MESSAGE_ID,
            |socket| {
                poll_timeout = socket.get_ref().read_timeout().ok().flatten();
                if std::mem::replace(&mut should_timeout, false) {
                    Err(tungstenite::Error::Io(std::io::Error::from(
                        ErrorKind::WouldBlock,
                    )))
                } else {
                    Err(tungstenite::Error::ConnectionClosed)
                }
            },
        ));
        let requests = join_server(&client_socket, &result, server)?;
        let expected_requests = start_and_subscribe_requests()
            .into_iter()
            .chain([
                thread_turns_list_request_payload(THREAD_TURNS_LIST_REQUEST_ID),
                thread_turns_list_request_payload(NEXT_THREAD_TURNS_LIST_REQUEST_ID),
            ])
            .collect::<Vec<_>>();

        assert_eq!(
            (result, requests, poll_timeout),
            (Ok(()), expected_requests, Some(Duration::from_secs(5)),),
        );
        Ok(())
    }
}
