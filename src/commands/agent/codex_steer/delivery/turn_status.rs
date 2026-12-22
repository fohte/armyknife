use std::os::unix::net::UnixStream;
use std::time::Instant;

use anyhow::Context;
use serde_json::json;
use tungstenite::WebSocket;

use super::history::{
    latest_turn as latest_turn_record, latest_turn_error_message,
    latest_turn_status as latest_status,
};
use super::{ItemsView, read_turns};

pub(in crate::commands::agent::codex_steer) fn latest_turn_status(
    socket: &mut WebSocket<UnixStream>,
    thread_id: &str,
    request_id: u64,
) -> anyhow::Result<Option<String>> {
    let (thread, _) = read_turns(socket, thread_id, request_id, 1, ItemsView::NotLoaded)
        .map_err(super::super::request_error_to_anyhow)?;
    Ok(latest_status(&thread).map(str::to_string))
}

pub(in crate::commands::agent::codex_steer) fn latest_turn_status_and_error_message(
    socket: &mut WebSocket<UnixStream>,
    thread_id: &str,
    request_id: u64,
) -> anyhow::Result<Option<(String, Option<String>)>> {
    latest_turn_status_and_error_message_raw(socket, thread_id, request_id)
        .map_err(super::super::request_error_to_anyhow)
}

pub(in crate::commands::agent::codex_steer) fn latest_turn_status_and_error_message_raw(
    socket: &mut WebSocket<UnixStream>,
    thread_id: &str,
    request_id: u64,
) -> std::result::Result<Option<(String, Option<String>)>, super::super::RequestError> {
    let (thread, _) = read_turns(socket, thread_id, request_id, 1, ItemsView::NotLoaded)?;
    Ok(latest_turn_record(&thread).map(|(_, status)| {
        (
            status.to_string(),
            latest_turn_error_message(&thread).map(str::to_string),
        )
    }))
}

pub(in crate::commands::agent::codex_steer) fn latest_turn_details(
    socket: &mut WebSocket<UnixStream>,
    thread_id: &str,
    request_id: u64,
) -> anyhow::Result<Option<(String, String)>> {
    let (thread, _) = read_turns(socket, thread_id, request_id, 1, ItemsView::NotLoaded)
        .map_err(super::super::request_error_to_anyhow)?;
    Ok(latest_turn_record(&thread)
        .map(|(turn_id, status)| (turn_id.to_string(), status.to_string())))
}

pub(in crate::commands::agent::codex_steer) fn latest_turn_details_until(
    socket: &mut WebSocket<UnixStream>,
    thread_id: &str,
    request_id: u64,
    deadline: Instant,
) -> anyhow::Result<Option<(String, String)>> {
    let request = super::super::RpcRequest {
        id: request_id,
        method: "thread/turns/list",
        payload: json!({
            "id": request_id,
            "method": "thread/turns/list",
            "params": {
                "threadId": thread_id,
                "limit": 1,
                "sortDirection": "desc",
                "itemsView": "notLoaded",
            },
        }),
    };
    let response = super::super::send_request_response_until(socket, &request, deadline)
        .map_err(super::super::request_error_to_anyhow)?;
    let turns = response
        .get("data")
        .and_then(serde_json::Value::as_array)
        .context("Codex app-server thread/turns/list response did not contain data")?;
    Ok(turns.first().and_then(|turn| {
        Some((
            turn.get("id")?.as_str()?.to_owned(),
            turn.get("status")?.as_str()?.to_owned(),
        ))
    }))
}
