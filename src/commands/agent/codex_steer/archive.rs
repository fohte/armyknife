use std::os::unix::net::UnixStream;

use anyhow::{Context, anyhow};
use serde_json::json;
use tungstenite::WebSocket;

use super::{
    Client, RequestError, RpcRequest, THREAD_ARCHIVE_REQUEST_ID, THREAD_UNARCHIVE_REQUEST_ID,
};

pub(crate) fn archive_thread(thread_id: &str) -> anyhow::Result<()> {
    let socket_path = super::control_socket_path()?;
    if !socket_path.exists() {
        return Err(anyhow!("Codex app-server control socket is unavailable"));
    }

    let mut client = Client::connect_to(&socket_path)?;
    client.archive_thread(thread_id)
}

pub(crate) fn unarchive_thread(thread_id: &str) -> anyhow::Result<()> {
    let mut client = Client::connect()?;
    unarchive_thread_on(&mut client.socket, thread_id)
        .map_err(super::request_error_to_anyhow)
        .context("failed to unarchive Codex thread")
}

/// A thread that is not archived counts as success.
pub(super) fn unarchive_thread_on(
    socket: &mut WebSocket<UnixStream>,
    thread_id: &str,
) -> Result<(), RequestError> {
    let not_archived = format!("no archived rollout found for thread id {thread_id}");
    match super::send_request(socket, &thread_unarchive_request(thread_id)) {
        Err(RequestError::Rejected(rejection))
            if rejection.code == Some(-32600)
                && rejection.message.as_deref() == Some(not_archived.as_str()) =>
        {
            Ok(())
        }
        result => result,
    }
}

impl Client {
    fn archive_thread(&mut self, thread_id: &str) -> anyhow::Result<()> {
        super::send_request(&mut self.socket, &thread_archive_request(thread_id))
            .map_err(super::request_error_to_anyhow)
            .context("failed to archive Codex thread")
    }
}

fn thread_archive_request(thread_id: &str) -> RpcRequest {
    RpcRequest {
        id: THREAD_ARCHIVE_REQUEST_ID,
        method: "thread/archive",
        payload: json!({
            "id": THREAD_ARCHIVE_REQUEST_ID,
            "method": "thread/archive",
            "params": {
                "threadId": thread_id,
            },
        }),
    }
}

fn thread_unarchive_request(thread_id: &str) -> RpcRequest {
    RpcRequest {
        id: THREAD_UNARCHIVE_REQUEST_ID,
        method: "thread/unarchive",
        payload: json!({
            "id": THREAD_UNARCHIVE_REQUEST_ID,
            "method": "thread/unarchive",
            "params": {
                "threadId": thread_id,
            },
        }),
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::{Value, json};
    use tungstenite::Message;

    use super::super::THREAD_UNARCHIVE_REQUEST_ID;
    use super::super::test_support::{
        ConnectedClientAndServer, connected_client_and_server_fixture,
    };
    use super::unarchive_thread_on;

    #[rstest]
    #[case::unarchived(json!({"result": {"thread": {}}}), Ok(()))]
    #[case::not_archived(
        json!({"error": {"code": -32600, "message": "no archived rollout found for thread id fixture-thread"}}),
        Ok(())
    )]
    #[case::other_rejection(
        json!({"error": {"code": -32600, "message": "unarchive rejected"}}),
        Err("Codex app-server `thread/unarchive` failed: unarchive rejected (code -32600)".to_string())
    )]
    fn unarchives_a_thread(
        connected_client_and_server_fixture: ConnectedClientAndServer,
        #[case] mut response: Value,
        #[case] expected: Result<(), String>,
    ) {
        let (mut client, mut server) = connected_client_and_server_fixture;
        let server_thread = std::thread::spawn(move || {
            let Message::Text(request) = server.read().expect("app-server request") else {
                panic!("Codex app-server received a non-text request");
            };
            response["id"] = json!(THREAD_UNARCHIVE_REQUEST_ID);
            server
                .send(Message::Text(response.to_string().into()))
                .expect("app-server response");
            serde_json::from_str::<Value>(&request).expect("request JSON")
        });

        let result = unarchive_thread_on(&mut client.socket, "fixture-thread")
            .map_err(|error| error.to_string());
        let request = server_thread.join().expect("app-server thread");

        assert_eq!(
            (result, request),
            (
                expected,
                json!({
                    "id": THREAD_UNARCHIVE_REQUEST_ID,
                    "method": "thread/unarchive",
                    "params": {"threadId": "fixture-thread"},
                }),
            ),
        );
    }
}
