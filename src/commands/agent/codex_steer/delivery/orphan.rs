use std::io::ErrorKind;

use super::super::{Client, RequestError, request_error_to_anyhow};
use super::{
    confirms_missing_rollout, latest_turn_details_raw, latest_turn_status_and_error_message_raw,
    resume_thread_once,
};

/// Which turn of a thread the app-server is running.
#[derive(Debug)]
pub(crate) enum RunningTurn {
    InProgress(String),
    /// Also for an app-server that is not running, because its queued input lives in memory.
    Idle,
    Refused(anyhow::Error),
    /// Asking again may answer.
    Unknown(anyhow::Error),
}

pub(crate) fn running_turn(thread_id: &str) -> RunningTurn {
    match Client::connect() {
        Ok(mut client) => client.running_turn(thread_id),
        Err(error) => connect_failure(error),
    }
}

fn connect_failure(error: anyhow::Error) -> RunningTurn {
    match error
        .downcast_ref::<std::io::Error>()
        .map(std::io::Error::kind)
    {
        Some(ErrorKind::NotFound | ErrorKind::ConnectionRefused) => RunningTurn::Idle,
        _ => RunningTurn::Unknown(error),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LatestTurnStatusRead {
    Available(Option<(String, Option<String>)>),
    Orphaned,
}

impl Client {
    fn running_turn(&mut self, thread_id: &str) -> RunningTurn {
        let request_id = match self.next_request_id() {
            Ok(request_id) => request_id,
            Err(error) => return RunningTurn::Unknown(error),
        };
        match latest_turn_details_raw(&mut self.socket, thread_id, request_id) {
            Ok(Some((turn_id, status))) if status == "inProgress" => {
                RunningTurn::InProgress(turn_id)
            }
            Ok(_) => RunningTurn::Idle,
            Err(error) if is_thread_not_loaded_rejection(&error, thread_id) => RunningTurn::Idle,
            Err(error @ RequestError::Rejected(_)) => {
                RunningTurn::Refused(request_error_to_anyhow(error))
            }
            Err(error) => RunningTurn::Unknown(request_error_to_anyhow(error)),
        }
    }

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
    #[case::in_progress(
        json!({"result": {"data": [{"id": "fixture-turn", "status": "inProgress"}]}}),
        r#"InProgress("fixture-turn")"#
    )]
    #[case::interrupted(
        json!({"result": {"data": [{"id": "fixture-turn", "status": "interrupted"}]}}),
        "Idle"
    )]
    #[case::no_turns(json!({"result": {"data": []}}), "Idle")]
    #[case::not_loaded(
        json!({"error": {"code": -32600, "message": "thread not loaded: fixture-thread-id"}}),
        "Idle"
    )]
    #[case::other_rejection(
        json!({"error": {"code": -32601, "message": "fixture rejection"}}),
        "Refused"
    )]
    #[case::malformed_response(json!({"result": {}}), "Unknown")]
    fn reads_the_running_turn(
        connected_client_and_server_fixture: ConnectedClientAndServer,
        #[case] mut response: Value,
        #[case] expected: &str,
    ) {
        let (mut client, mut server) = connected_client_and_server_fixture;
        response["id"] = json!(TURN_STATUS_READ_REQUEST_ID_START);
        let server_thread = std::thread::spawn(move || -> anyhow::Result<()> {
            server.read()?;
            server.send(Message::Text(response.to_string().into()))?;
            Ok(())
        });

        let turn = client.running_turn("fixture-thread-id");
        join_server(&client.socket, &Ok(()), server_thread).expect("server request");

        assert_eq!(summary(turn), expected);
    }

    #[rstest]
    #[case::no_socket(ErrorKind::NotFound, "Idle")]
    #[case::nobody_listens(ErrorKind::ConnectionRefused, "Idle")]
    #[case::timed_out(ErrorKind::TimedOut, "Unknown")]
    fn reads_no_running_turn_without_an_app_server(
        #[case] kind: ErrorKind,
        #[case] expected: &str,
    ) {
        let error = anyhow::Error::from(std::io::Error::from(kind)).context("fixture connect");

        assert_eq!(summary(connect_failure(error)), expected);
    }

    /// The variant, without the text of its error.
    fn summary(turn: RunningTurn) -> String {
        match turn {
            RunningTurn::Refused(_) => "Refused".to_owned(),
            RunningTurn::Unknown(_) => "Unknown".to_owned(),
            turn => format!("{turn:?}"),
        }
    }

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
