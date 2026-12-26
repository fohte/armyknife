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
    latest_turn_details_raw(socket, thread_id, request_id)
        .map_err(super::super::request_error_to_anyhow)
}

pub(super) fn latest_turn_details_raw(
    socket: &mut WebSocket<UnixStream>,
    thread_id: &str,
    request_id: u64,
) -> std::result::Result<Option<(String, String)>, super::super::RequestError> {
    let (thread, _) = read_turns(socket, thread_id, request_id, 1, ItemsView::NotLoaded)?;
    Ok(latest_turn_record(&thread)
        .map(|(turn_id, status)| (turn_id.to_string(), status.to_string())))
}

pub(in crate::commands::agent::codex_steer) fn latest_turn_details_until(
    socket: &mut WebSocket<UnixStream>,
    thread_id: &str,
    request_id: u64,
    deadline: Instant,
) -> anyhow::Result<Option<(String, String)>> {
    let request = super::thread_turns_list_request(thread_id, request_id, 1, ItemsView::NotLoaded);
    let response = super::super::send_request_response_until(socket, &request, deadline)
        .map_err(super::super::request_error_to_anyhow)?;
    let turns = response
        .get("data")
        .cloned()
        .context("Codex app-server thread/turns/list response did not contain data")?;
    let thread = json!({"turns": turns});
    Ok(latest_turn_record(&thread)
        .map(|(turn_id, status)| (turn_id.to_string(), status.to_string())))
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use rstest::rstest;
    use serde_json::{Value, json};
    use tungstenite::Message;

    use super::*;
    use crate::commands::agent::codex_steer::RESPONSE_TIMEOUT;
    use crate::commands::agent::codex_steer::test_support::{
        connected_client_and_server, join_server,
    };

    fn read_request(socket: &mut WebSocket<UnixStream>) -> anyhow::Result<Value> {
        let Message::Text(request) = socket.read()? else {
            anyhow::bail!("Codex app-server received a non-text request");
        };
        Ok(serde_json::from_str(&request)?)
    }

    fn send_response(socket: &mut WebSocket<UnixStream>, result: Value) -> anyhow::Result<()> {
        socket.send(Message::Text(
            json!({"id": 100, "result": result}).to_string().into(),
        ))?;
        Ok(())
    }

    #[rstest]
    #[case::turn(json!({"data": [{"id": "turn-a", "status": "inProgress"}]}), Some(("turn-a".to_owned(), "inProgress".to_owned())))]
    #[case::empty(json!({"data": []}), None)]
    fn reads_latest_turn_details(
        #[case] response: Value,
        #[case] expected: Option<(String, String)>,
    ) -> anyhow::Result<()> {
        let (mut client, server_socket) = connected_client_and_server()?;
        let server = std::thread::spawn(move || -> anyhow::Result<Value> {
            let mut socket = server_socket;
            let request = read_request(&mut socket)?;
            send_response(&mut socket, response)?;
            Ok(request)
        });
        let result = client
            .latest_turn_details_until("thread-a", Instant::now() + RESPONSE_TIMEOUT)
            .map_err(|error| error.to_string());
        let client_status = result.as_ref().map(|_| ()).map_err(Clone::clone);
        let request = join_server(&client.socket, &client_status, server)?;
        assert_eq!(
            (result, request),
            (
                Ok(expected),
                json!({
                    "id": 100,
                    "method": "thread/turns/list",
                    "params": {
                        "threadId": "thread-a",
                        "limit": 1,
                        "sortDirection": "desc",
                        "itemsView": "notLoaded",
                    },
                }),
            )
        );
        Ok(())
    }

    #[test]
    fn missing_turn_data_returns_an_error() -> anyhow::Result<()> {
        let (mut client, server_socket) = connected_client_and_server()?;
        let server = std::thread::spawn(move || -> anyhow::Result<()> {
            let mut socket = server_socket;
            let _ = read_request(&mut socket)?;
            send_response(&mut socket, json!({"thread": {}}))
        });
        let result = client
            .latest_turn_details_until("thread-a", Instant::now() + RESPONSE_TIMEOUT)
            .map(|_| ())
            .map_err(|error| format!("{error:#}"));
        server
            .join()
            .map_err(|_| anyhow::anyhow!("Codex app-server test thread panicked"))??;
        assert_eq!(
            result,
            Err("Codex app-server thread/turns/list response did not contain data".to_owned())
        );
        Ok(())
    }
}
