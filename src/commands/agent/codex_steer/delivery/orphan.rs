use super::super::{Client, RequestError, request_error_to_anyhow};
use super::{
    confirms_missing_rollout, latest_turn_status_and_error_message_raw, resume_thread_once,
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LatestTurnStatusRead {
    Available(Option<(String, Option<String>)>),
    Orphaned,
}

impl Client {
    pub(crate) fn latest_turn_status_or_orphaned(
        &mut self,
        thread_id: &str,
    ) -> anyhow::Result<LatestTurnStatusRead> {
        let request_id = self.next_request_id()?;
        match latest_turn_status_and_error_message_raw(&mut self.socket, thread_id, request_id) {
            Ok(turn) => Ok(LatestTurnStatusRead::Available(turn)),
            Err(error) if is_thread_not_loaded_rejection(&error, thread_id) => {
                let resume_request_id = self.next_request_id()?;
                match resume_thread_once(&mut self.socket, thread_id, resume_request_id) {
                    Err(resume_error) if confirms_missing_rollout(&resume_error, thread_id) => {
                        Ok(LatestTurnStatusRead::Orphaned)
                    }
                    Err(resume_error) => Err(request_error_to_anyhow(resume_error)),
                    Ok(()) => Err(request_error_to_anyhow(error)),
                }
            }
            Err(error) => Err(request_error_to_anyhow(error)),
        }
    }
}

fn is_thread_not_loaded_rejection(error: &RequestError, thread_id: &str) -> bool {
    let expected_message = format!("thread not loaded: {thread_id}");
    matches!(
        error,
        RequestError::Rejected(rejection)
            if rejection.method == "thread/turns/list"
                && rejection.code == Some(-32600)
                && rejection.message.as_deref() == Some(expected_message.as_str())
    )
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::{Value, json};
    use tungstenite::Message;

    use super::super::super::TURN_STATUS_READ_REQUEST_ID_START;
    use super::super::super::test_support::{
        ConnectedClientAndServer, connected_client_and_server_fixture, join_server,
    };
    use super::*;

    #[rstest]
    fn confirms_orphaned_thread_with_exact_list_and_resume_rejections(
        connected_client_and_server_fixture: ConnectedClientAndServer,
    ) {
        let (mut client, mut server) = connected_client_and_server_fixture;
        let server_thread = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let list_request = server.read()?.into_text()?;
            server.send(Message::Text(
                json!({
                    "id": TURN_STATUS_READ_REQUEST_ID_START,
                    "error": {
                        "code": -32600,
                        "message": "thread not loaded: fixture-thread-id",
                    },
                })
                .to_string()
                .into(),
            ))?;
            let resume_request = server.read()?.into_text()?;
            server.send(Message::Text(
                json!({
                    "id": TURN_STATUS_READ_REQUEST_ID_START + 1,
                    "error": {
                        "code": -32600,
                        "message": "no rollout found for thread id fixture-thread-id",
                    },
                })
                .to_string()
                .into(),
            ))?;
            Ok(vec![
                serde_json::from_str(&list_request)?,
                serde_json::from_str(&resume_request)?,
            ])
        });

        let status = client.latest_turn_status_or_orphaned("fixture-thread-id");
        let client_result = status.as_ref().map(|_| ()).map_err(ToString::to_string);
        let requests =
            join_server(&client.socket, &client_result, server_thread).expect("server requests");

        assert_eq!(
            (status.expect("orphaned result"), requests),
            (
                LatestTurnStatusRead::Orphaned,
                vec![
                    json!({
                        "id": TURN_STATUS_READ_REQUEST_ID_START,
                        "method": "thread/turns/list",
                        "params": {
                            "threadId": "fixture-thread-id",
                            "limit": 1,
                            "sortDirection": "desc",
                            "itemsView": "notLoaded",
                        },
                    }),
                    json!({
                        "id": TURN_STATUS_READ_REQUEST_ID_START + 1,
                        "method": "thread/resume",
                        "params": {
                            "threadId": "fixture-thread-id",
                            "excludeTurns": true,
                        },
                    }),
                ],
            ),
        );
    }

    #[rstest]
    #[case::different_thread_id(
        -32600,
        "thread not loaded: another-thread",
        "Codex app-server `thread/turns/list` failed: thread not loaded: another-thread (code -32600)"
    )]
    #[case::wrong_error_code(
        -32601,
        "thread not loaded: fixture-thread-id",
        "Codex app-server `thread/turns/list` failed: thread not loaded: fixture-thread-id (code -32601)"
    )]
    fn does_not_treat_a_thread_list_error_as_orphaned_without_exact_rejection(
        connected_client_and_server_fixture: ConnectedClientAndServer,
        #[case] code: i32,
        #[case] message: &str,
        #[case] expected_error: &str,
    ) {
        let (mut client, mut server) = connected_client_and_server_fixture;
        let message = message.to_owned();
        let server_thread = std::thread::spawn(
            move || -> anyhow::Result<(Value, Option<Value>)> {
                let request = server.read()?.into_text()?;
                server.send(Message::Text(
                json!({"id": TURN_STATUS_READ_REQUEST_ID_START, "error": {"code": code, "message": message}})
                    .to_string()
                    .into(),
            ))?;
                let unexpected_resume = match server.read() {
                    Ok(Message::Text(request)) => Some(serde_json::from_str(&request)?),
                    Ok(_) | Err(_) => None,
                };
                Ok((serde_json::from_str(&request)?, unexpected_resume))
            },
        );

        let status = client.latest_turn_status_or_orphaned("fixture-thread-id");
        let client_result = status.as_ref().map(|_| ()).map_err(ToString::to_string);
        let requests =
            join_server(&client.socket, &client_result, server_thread).expect("server requests");

        assert_eq!(
            (
                status.map(|_| ()).map_err(|error| error.to_string()),
                requests
            ),
            (
                Err(expected_error.to_string()),
                (
                    json!({
                        "id": TURN_STATUS_READ_REQUEST_ID_START,
                        "method": "thread/turns/list",
                        "params": {
                            "threadId": "fixture-thread-id",
                            "limit": 1,
                            "sortDirection": "desc",
                            "itemsView": "notLoaded",
                        },
                    }),
                    None,
                ),
            ),
        );
    }

    #[rstest]
    fn does_not_resume_a_thread_when_turns_list_succeeds(
        connected_client_and_server_fixture: ConnectedClientAndServer,
    ) {
        let (mut client, mut server) = connected_client_and_server_fixture;
        let server_thread = std::thread::spawn(move || -> anyhow::Result<Value> {
            let request = server.read()?.into_text()?;
            server.send(Message::Text(
                json!({
                    "id": TURN_STATUS_READ_REQUEST_ID_START,
                    "result": {
                        "data": [{"id": "fixture-turn", "status": "inProgress"}],
                        "nextCursor": null,
                        "backwardsCursor": null,
                    },
                })
                .to_string()
                .into(),
            ))?;
            serde_json::from_str(&request).map_err(anyhow::Error::from)
        });

        let status = client.latest_turn_status_or_orphaned("fixture-thread-id");
        let client_result = status.as_ref().map(|_| ()).map_err(ToString::to_string);
        let request =
            join_server(&client.socket, &client_result, server_thread).expect("server request");

        assert_eq!(
            (status.expect("turn status"), request),
            (
                LatestTurnStatusRead::Available(Some(("inProgress".to_string(), None,))),
                json!({
                    "id": TURN_STATUS_READ_REQUEST_ID_START,
                    "method": "thread/turns/list",
                    "params": {
                        "threadId": "fixture-thread-id",
                        "limit": 1,
                        "sortDirection": "desc",
                        "itemsView": "notLoaded",
                    },
                }),
            ),
        );
    }

    #[rstest]
    fn does_not_treat_a_resumable_thread_as_orphaned(
        connected_client_and_server_fixture: ConnectedClientAndServer,
    ) {
        let (mut client, mut server) = connected_client_and_server_fixture;
        let server_thread = std::thread::spawn(move || -> anyhow::Result<Vec<Value>> {
            let list_request = server.read()?.into_text()?;
            server.send(Message::Text(
                json!({
                    "id": TURN_STATUS_READ_REQUEST_ID_START,
                    "error": {
                        "code": -32600,
                        "message": "thread not loaded: fixture-thread-id",
                    },
                })
                .to_string()
                .into(),
            ))?;
            let resume_request = server.read()?.into_text()?;
            server.send(Message::Text(
                json!({
                    "id": TURN_STATUS_READ_REQUEST_ID_START + 1,
                    "result": {"thread": {"id": "fixture-thread-id"}},
                })
                .to_string()
                .into(),
            ))?;
            Ok(vec![
                serde_json::from_str(&list_request)?,
                serde_json::from_str(&resume_request)?,
            ])
        });

        let status = client.latest_turn_status_or_orphaned("fixture-thread-id");
        let client_result = status.as_ref().map(|_| ()).map_err(ToString::to_string);
        let requests =
            join_server(&client.socket, &client_result, server_thread).expect("server requests");

        assert_eq!(
            (
                status.map(|_| ()).map_err(|error| error.to_string()),
                requests
                    .iter()
                    .map(|request| request["method"].as_str())
                    .collect::<Vec<_>>(),
            ),
            (
                Err("Codex app-server `thread/turns/list` failed: thread not loaded: fixture-thread-id (code -32600)".to_string()),
                vec![Some("thread/turns/list"), Some("thread/resume")],
            ),
        );
    }
}
