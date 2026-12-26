//! Delivers a message to a Codex thread through the persistent app-server.
//!
//! The control socket speaks WebSocket rather than newline-delimited JSON.
//! `turn/start` uses Codex's `StartOrSteer` input mode, so the same request
//! starts a turn for an idle thread or injects input into its active turn.

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow};
use serde_json::{Value, json};
use thiserror::Error;
use tungstenite::{Message, WebSocket, client};

use crate::commands::agent::types::ReasoningEffort;

const INITIALIZE_REQUEST_ID: u64 = 1;
const TURN_STATUS_READ_REQUEST_ID_START: u64 = 100;
const TURN_START_REQUEST_ID: u64 = 3;
const THREAD_ARCHIVE_REQUEST_ID: u64 = 3;
const THREAD_UNARCHIVE_REQUEST_ID: u64 = 3;
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_THREAD_STARTED_TIMEOUT: Duration = Duration::from_secs(600);

mod archive;
mod delivery;
mod history;
mod interrupt;
mod launch_lock;
mod rpc;
mod subagent;

pub(crate) use delivery::{LatestTurnStatusRead, RunningTurn, running_turn};
use rpc::{
    ignore_interrupted_read, send_request, send_request_and_collect_notifications,
    send_request_and_collect_notifications_until, send_request_response,
    send_request_response_until,
};

pub(crate) use archive::{archive_thread, unarchive_thread};
pub(crate) use interrupt::interrupt_turn;
pub use launch_lock::{acquire_launch_lock, acquire_launch_lock_with_timeout};

pub type Result<T> = std::result::Result<T, DeliveryError>;

#[derive(Debug, Error)]
pub enum DeliveryError {
    /// The request was rejected or the target turn ended without a matching history item.
    #[error("Codex app-server did not deliver the message: {0:#}")]
    NotDelivered(anyhow::Error),
    /// The request may have been accepted, but delivery could not be confirmed.
    #[error("Codex app-server delivery is unconfirmed: {0:#}")]
    Unconfirmed(anyhow::Error),
}

#[derive(Debug, Error)]
enum RequestError {
    #[error("{0}")]
    Rejected(RpcRejection),
    #[error("{0:#}")]
    Transport(anyhow::Error),
}

#[derive(Debug)]
struct RpcRejection {
    method: String,
    code: Option<i64>,
    message: Option<String>,
    display_message: String,
}

impl RpcRejection {
    fn new(method: &str, error: &Value) -> Self {
        Self {
            method: method.to_string(),
            code: error.get("code").and_then(Value::as_i64),
            message: error
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_string),
            display_message: rpc_error(error),
        }
    }

    fn is_thread_without_turns_error(&self) -> bool {
        let Some(message) = &self.message else {
            return false;
        };
        message.contains("list_turns is not supported yet")
            || message.contains("is not materialized yet; includeTurns is unavailable")
            || message.contains("is not materialized yet; thread/turns/list is unavailable")
    }
}

impl std::fmt::Display for RpcRejection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "Codex app-server `{}` failed: {}",
            self.method, self.display_message
        )
    }
}

impl std::error::Error for RpcRejection {}

struct RpcRequest {
    id: u64,
    method: &'static str,
    payload: Value,
}

/// An initialized connection to the persistent Codex app-server.
///
/// Connect before launching a Codex pane so `thread/started` cannot be emitted
/// before this client begins listening for it.
pub struct Client {
    socket: WebSocket<UnixStream>,
    next_request_id: u64,
}

impl Client {
    /// Connects to the control socket and completes the app-server handshake.
    pub fn connect() -> anyhow::Result<Self> {
        let socket_path = control_socket_path()?;
        Self::connect_to(&socket_path)
    }

    pub(crate) fn connect_with_timeout(timeout: Duration) -> anyhow::Result<Self> {
        let socket_path = control_socket_path()?;
        Self::connect_to_with_timeout(&socket_path, timeout)
    }

    pub(crate) fn connect_to(socket_path: &Path) -> anyhow::Result<Self> {
        Self::connect_to_with_timeout(socket_path, RESPONSE_TIMEOUT)
    }

    fn connect_to_with_timeout(socket_path: &Path, timeout: Duration) -> anyhow::Result<Self> {
        let stream = UnixStream::connect(socket_path).with_context(|| {
            format!(
                "failed to connect to Codex app-server control socket {}",
                socket_path.display()
            )
        })?;
        Self::connect_stream_with_timeout(stream, timeout)
    }

    pub(crate) fn connect_stream(stream: UnixStream) -> anyhow::Result<Self> {
        Self::connect_stream_with_timeout(stream, RESPONSE_TIMEOUT)
    }

    fn connect_stream_with_timeout(stream: UnixStream, timeout: Duration) -> anyhow::Result<Self> {
        stream
            .set_read_timeout(Some(timeout))
            .context("failed to set Codex app-server read timeout")?;
        stream
            .set_write_timeout(Some(timeout))
            .context("failed to set Codex app-server write timeout")?;

        let (mut socket, _) = client("ws://localhost/rpc", stream)
            .map_err(|error| anyhow!(error))
            .context("Codex app-server WebSocket handshake failed")?;

        send_request(&mut socket, &initialize_request()).map_err(request_error_to_anyhow)?;

        Ok(Self {
            socket,
            next_request_id: TURN_STATUS_READ_REQUEST_ID_START,
        })
    }

    /// Waits for the top-level thread created in `cwd` and returns its ID.
    pub fn wait_for_thread_started(&mut self, cwd: &Path) -> anyhow::Result<String> {
        self.wait_for_thread_started_with_timeout(cwd, DEFAULT_THREAD_STARTED_TIMEOUT)
    }

    /// Waits for the top-level thread created in `cwd` using a custom read timeout.
    pub fn wait_for_thread_started_with_timeout(
        &mut self,
        cwd: &Path,
        timeout: Duration,
    ) -> anyhow::Result<String> {
        wait_for_thread_started_with_reader(
            |remaining| {
                self.socket
                    .get_ref()
                    .set_read_timeout(Some(remaining))
                    .context("failed to set Codex app-server read timeout")?;
                thread_started_read(self.socket.read())
                    .context("failed to read Codex app-server `thread/started` notification")
            },
            cwd,
            timeout,
        )
    }

    /// Starts the initial turn and waits for Codex to record its input.
    ///
    /// Applies `effort` to this and subsequent turns.
    /// Delivery checks can wait while an active turn has not recorded the input.
    pub fn start_turn(
        &mut self,
        thread_id: &str,
        content: &str,
        effort: Option<ReasoningEffort>,
    ) -> Result<()> {
        let client_user_message_id = uuid::Uuid::new_v4().to_string();
        delivery::send_and_confirm(
            &mut self.socket,
            thread_id,
            content,
            effort,
            &client_user_message_id,
        )
    }

    /// Lists the models available from the app-server's configured provider.
    pub fn list_models(&mut self) -> anyhow::Result<Value> {
        collect_model_pages(|cursor| {
            let id = self.next_request_id()?;
            let params = match cursor {
                Some(cursor) => json!({ "includeHidden": false, "cursor": cursor }),
                None => json!({ "includeHidden": false }),
            };
            let request = RpcRequest {
                id,
                method: "model/list",
                payload: json!({
                    "id": id,
                    "method": "model/list",
                    "params": params,
                }),
            };
            send_request_response(&mut self.socket, &request).map_err(request_error_to_anyhow)
        })
    }

    /// Reads the status of the latest turn recorded for `thread_id`.
    pub(crate) fn latest_turn_status(&mut self, thread_id: &str) -> anyhow::Result<Option<String>> {
        let request_id = self.next_request_id()?;
        delivery::latest_turn_status(&mut self.socket, thread_id, request_id)
    }

    pub(crate) fn latest_turn_status_and_error_message(
        &mut self,
        thread_id: &str,
    ) -> anyhow::Result<Option<(String, Option<String>)>> {
        let request_id = self.next_request_id()?;
        delivery::latest_turn_status_and_error_message(&mut self.socket, thread_id, request_id)
    }

    pub(crate) fn latest_turn_details_until(
        &mut self,
        thread_id: &str,
        deadline: Instant,
    ) -> anyhow::Result<Option<(String, String)>> {
        let request_id = self.next_request_id()?;
        delivery::latest_turn_details_until(&mut self.socket, thread_id, request_id, deadline)
    }

    fn next_request_id(&mut self) -> anyhow::Result<u64> {
        let request_id = self.next_request_id;
        self.next_request_id = request_id
            .checked_add(1)
            .context("Codex app-server request ID space was exhausted")?;
        Ok(request_id)
    }
}

/// Sends `content` to the Codex thread identified by `thread_id`.
pub fn send_message(thread_id: &str, content: &str) -> Result<()> {
    let mut client = Client::connect().map_err(DeliveryError::NotDelivered)?;
    client.start_turn(thread_id, content, None)
}

pub(crate) fn fork_thread(
    thread_id: &str,
    before_turn_id: &str,
) -> anyhow::Result<(String, PathBuf)> {
    history::fork_thread(thread_id, before_turn_id)
}

fn control_socket_path() -> anyhow::Result<PathBuf> {
    let codex_home = crate::shared::dirs::codex_home_dir()
        .context("could not determine CODEX_HOME for the app-server control socket")?;
    Ok(codex_home
        .join("app-server-control")
        .join("app-server-control.sock"))
}

fn initialize_request() -> RpcRequest {
    RpcRequest {
        id: INITIALIZE_REQUEST_ID,
        method: "initialize",
        payload: json!({
            "id": INITIALIZE_REQUEST_ID,
            "method": "initialize",
            "params": {
                "clientInfo": {
                    "name": "armyknife",
                    "title": "armyknife",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "capabilities": {
                    "experimentalApi": true,
                },
            },
        }),
    }
}

fn collect_model_pages(
    mut fetch_page: impl FnMut(Option<&str>) -> anyhow::Result<Value>,
) -> anyhow::Result<Value> {
    let mut cursor = None;
    let mut models = Vec::new();
    loop {
        let mut page = fetch_page(cursor.as_deref())?;
        let mut page_models = page
            .get_mut("data")
            .and_then(Value::as_array_mut)
            .cloned()
            .ok_or_else(|| anyhow!("Codex app-server `model/list` response has no model data"))?;
        models.append(&mut page_models);
        cursor = page
            .get("nextCursor")
            .and_then(Value::as_str)
            .map(str::to_string);
        if cursor.is_none() {
            return Ok(json!({ "data": models }));
        }
    }
}

fn turn_start_request(
    thread_id: &str,
    content: &str,
    effort: Option<ReasoningEffort>,
    client_user_message_id: &str,
) -> RpcRequest {
    turn_start_request_with_id(
        TURN_START_REQUEST_ID,
        thread_id,
        content,
        effort,
        client_user_message_id,
    )
}

fn turn_start_request_with_id(
    request_id: u64,
    thread_id: &str,
    content: &str,
    effort: Option<ReasoningEffort>,
    client_user_message_id: &str,
) -> RpcRequest {
    let mut params = json!({
        "threadId": thread_id,
        "clientUserMessageId": client_user_message_id,
        "input": [{
            "type": "text",
            "text": content,
            "textElements": [],
        }],
    });
    if let Some(effort) = effort {
        params["effort"] = json!(effort.as_str());
    }

    RpcRequest {
        id: request_id,
        method: "turn/start",
        payload: json!({
            "id": request_id,
            "method": "turn/start",
            "params": params,
        }),
    }
}

fn wait_for_thread_started_with_reader<R>(
    mut read_with_timeout: R,
    cwd: &Path,
    timeout: Duration,
) -> anyhow::Result<String>
where
    R: FnMut(Duration) -> anyhow::Result<ThreadStartedRead>,
{
    let deadline = Instant::now()
        .checked_add(timeout)
        .context("Codex app-server wait timeout is out of range")?;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(thread_started_timeout_error(timeout));
        }
        let message = match read_with_timeout(remaining)? {
            ThreadStartedRead::Message(message) => message,
            ThreadStartedRead::Interrupted => continue,
            ThreadStartedRead::TimedOut => return Err(thread_started_timeout_error(timeout)),
        };
        if let Some(thread_id) = thread_started_from_message(message, cwd)? {
            return Ok(thread_id);
        }
    }
}

#[cfg(test)]
fn wait_for_thread_started<R>(mut read: R, cwd: &Path) -> anyhow::Result<String>
where
    R: FnMut() -> tungstenite::Result<Message>,
{
    wait_for_thread_started_with_reader(
        |_| {
            thread_started_read(read())
                .context("failed to read Codex app-server `thread/started` notification")
        },
        cwd,
        Duration::from_secs(1),
    )
}

enum ThreadStartedRead {
    Message(Message),
    Interrupted,
    TimedOut,
}

fn thread_started_read(result: tungstenite::Result<Message>) -> anyhow::Result<ThreadStartedRead> {
    match result {
        Ok(message) => Ok(ThreadStartedRead::Message(message)),
        Err(tungstenite::Error::Io(error)) if error.kind() == std::io::ErrorKind::Interrupted => {
            Ok(ThreadStartedRead::Interrupted)
        }
        Err(tungstenite::Error::Io(error))
            if matches!(
                error.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            Ok(ThreadStartedRead::TimedOut)
        }
        Err(error) => Err(anyhow!(error)),
    }
}

fn thread_started_timeout_error(timeout: Duration) -> anyhow::Error {
    anyhow!(
        "timed out waiting for Codex app-server `thread/started` notification after {} seconds",
        timeout.as_secs_f64()
    )
}

fn thread_started_from_message(message: Message, cwd: &Path) -> anyhow::Result<Option<String>> {
    match message {
        Message::Text(text) => {
            let notification: Value = serde_json::from_str(&text)
                .context("invalid JSON in `thread/started` notification")?;
            Ok(thread_started_id(&notification, cwd))
        }
        Message::Close(frame) => Err(anyhow!(
            "Codex app-server closed while waiting for `thread/started`: {frame:?}"
        )),
        Message::Binary(_) | Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => Ok(None),
    }
}

fn thread_started_id(notification: &Value, cwd: &Path) -> Option<String> {
    if notification.get("method").and_then(Value::as_str) != Some("thread/started") {
        return None;
    }

    let thread = notification.get("params")?.get("thread")?;
    if thread
        .get("parentThreadId")
        .is_some_and(|parent| !parent.is_null())
    {
        return None;
    }
    if !paths_refer_to_same_location(Path::new(thread.get("cwd")?.as_str()?), cwd) {
        return None;
    }

    thread.get("id")?.as_str().map(str::to_string)
}

fn paths_refer_to_same_location(left: &Path, right: &Path) -> bool {
    match (std::fs::canonicalize(left), std::fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

fn request_error_to_anyhow(error: RequestError) -> anyhow::Error {
    match error {
        RequestError::Rejected(error) => anyhow::Error::new(error),
        RequestError::Transport(error) => error,
    }
}

fn rpc_error(error: &Value) -> String {
    let Some(message) = error.get("message").and_then(Value::as_str) else {
        return error.to_string();
    };
    match error.get("code").and_then(Value::as_i64) {
        Some(code) => format!("{message} (code {code})"),
        None => message.to_string(),
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::net::Shutdown;
    use std::os::unix::net::UnixStream;
    use std::thread::JoinHandle;
    use std::time::Duration;

    use anyhow::anyhow;
    use rstest::fixture;
    use tungstenite::{WebSocket, accept, client};

    use super::{Client, TURN_STATUS_READ_REQUEST_ID_START};

    pub(crate) type ConnectedClientAndServer = (Client, WebSocket<UnixStream>);

    pub(crate) fn accept_with_read_timeout(
        stream: UnixStream,
    ) -> anyhow::Result<WebSocket<UnixStream>> {
        // Bound server reads so a broken client path cannot strand the test thread.
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        accept(stream).map_err(anyhow::Error::from)
    }

    pub(crate) fn connected_client_and_server() -> anyhow::Result<(Client, WebSocket<UnixStream>)> {
        let (client_stream, server_stream) = UnixStream::pair()?;
        let server = std::thread::spawn(move || accept_with_read_timeout(server_stream));
        let (socket, _) = client("ws://localhost/rpc", client_stream)?;
        let server = server
            .join()
            .map_err(|_| anyhow!("Codex app-server test thread panicked"))??;

        Ok((
            Client {
                socket,
                next_request_id: TURN_STATUS_READ_REQUEST_ID_START,
            },
            server,
        ))
    }

    #[fixture]
    pub(crate) fn connected_client_and_server_fixture() -> ConnectedClientAndServer {
        connected_client_and_server().expect("connected sockets")
    }

    pub(crate) fn join_server<T>(
        client_socket: &WebSocket<UnixStream>,
        client_result: &std::result::Result<(), String>,
        server: JoinHandle<anyhow::Result<T>>,
    ) -> anyhow::Result<T> {
        if client_result.is_err() {
            // Release the peer before joining so a failed client cannot leave its read blocked.
            let _ = client_socket.get_ref().shutdown(Shutdown::Both);
        }

        let server_result = server.join().map_err(|_| match client_result {
            Err(client_error) => anyhow!(
                "Codex app-server test thread panicked after client operation failed: {client_error}"
            ),
            Ok(()) => anyhow!("Codex app-server test thread panicked"),
        })?;
        server_result.map_err(|server_error| match client_result {
            Err(client_error) => {
                server_error.context(format!("client operation also failed: {client_error}"))
            }
            Ok(()) => server_error,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;
    use test_support::{connected_client_and_server, join_server};

    #[test]
    fn collects_all_model_list_pages() {
        let mut cursors = Vec::new();
        let models = collect_model_pages(|cursor| {
            cursors.push(cursor.map(str::to_string));
            Ok(match cursor {
                None => json!({
                    "data": [{"model": "fixture-model-first"}],
                    "nextCursor": "fixture-cursor-next",
                }),
                Some("fixture-cursor-next") => json!({
                    "data": [{"model": "fixture-model-second"}],
                    "nextCursor": null,
                }),
                Some(_) => json!({"data": [], "nextCursor": null}),
            })
        })
        .expect("model pages");

        assert_eq!(
            (models, cursors),
            (
                json!({
                    "data": [
                        {"model": "fixture-model-first"},
                        {"model": "fixture-model-second"},
                    ],
                }),
                vec![None, Some("fixture-cursor-next".to_string())],
            ),
        );
    }

    #[test]
    fn sends_model_list_requests_and_collects_their_pages() {
        let (mut client, mut server) = connected_client_and_server().expect("connected sockets");
        let server_thread = std::thread::spawn(move || {
            let first_request = server.read().expect("first model/list request");
            let first_request: Value =
                serde_json::from_str(first_request.to_text().expect("text request"))
                    .expect("request JSON");
            server
                .send(Message::Text(
                    json!({
                        "id": TURN_STATUS_READ_REQUEST_ID_START,
                        "result": {
                            "data": [{"model": "fixture-model-first"}],
                            "nextCursor": "fixture-cursor-next",
                        },
                    })
                    .to_string()
                    .into(),
                ))
                .expect("first model/list response");

            let next_request = server.read().expect("next model/list request");
            let next_request: Value =
                serde_json::from_str(next_request.to_text().expect("text request"))
                    .expect("request JSON");
            server
                .send(Message::Text(
                    json!({
                        "id": TURN_STATUS_READ_REQUEST_ID_START + 1,
                        "result": {
                            "data": [{"model": "fixture-model-second"}],
                            "nextCursor": null,
                        },
                    })
                    .to_string()
                    .into(),
                ))
                .expect("next model/list response");
            (first_request, next_request)
        });

        let models = client.list_models().expect("models");
        let requests = server_thread.join().expect("server thread");

        assert_eq!(
            (models, requests),
            (
                json!({
                    "data": [
                        {"model": "fixture-model-first"},
                        {"model": "fixture-model-second"},
                    ],
                }),
                (
                    json!({
                        "id": TURN_STATUS_READ_REQUEST_ID_START,
                        "method": "model/list",
                        "params": {"includeHidden": false},
                    }),
                    json!({
                        "id": TURN_STATUS_READ_REQUEST_ID_START + 1,
                        "method": "model/list",
                        "params": {
                            "includeHidden": false,
                            "cursor": "fixture-cursor-next",
                        },
                    }),
                ),
            ),
        );
    }

    #[test]
    fn reads_latest_turn_status_without_loading_turn_items() {
        let (mut client, mut server) = connected_client_and_server().expect("connected sockets");
        let server_thread = std::thread::spawn(move || {
            let request = server.read().expect("thread/turns/list request");
            let request: Value = serde_json::from_str(request.to_text().expect("text request"))
                .expect("request JSON");
            server
                .send(Message::Text(
                    json!({
                        "id": TURN_STATUS_READ_REQUEST_ID_START,
                        "result": {
                            "data": [{"id": "turn-new", "status": "inProgress"}],
                            "nextCursor": null,
                            "backwardsCursor": "cursor",
                        },
                    })
                    .to_string()
                    .into(),
                ))
                .expect("thread/turns/list response");
            request
        });

        let status = client
            .latest_turn_status("fixture-thread-id")
            .expect("turn status");
        let request = server_thread.join().expect("server thread");
        assert_eq!(
            (request, status),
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
                Some("inProgress".to_string()),
            ),
        );
    }

    #[test]
    fn reads_latest_turn_status_and_error_message_without_loading_turn_items() {
        let (mut client, mut server) = connected_client_and_server().expect("connected sockets");
        let server_thread = std::thread::spawn(move || {
            let request = server.read().expect("thread/turns/list request");
            let request: Value = serde_json::from_str(request.to_text().expect("text request"))
                .expect("request JSON");
            server
                .send(Message::Text(
                    json!({
                        "id": TURN_STATUS_READ_REQUEST_ID_START,
                        "result": {
                            "data": [{
                                "id": "turn-new",
                                "status": "failed",
                                "error": {"message": "Synthetic generation failure."},
                            }],
                            "nextCursor": null,
                            "backwardsCursor": "cursor",
                        },
                    })
                    .to_string()
                    .into(),
                ))
                .expect("thread/turns/list response");
            request
        });

        let turn = client
            .latest_turn_status_and_error_message("fixture-thread-id")
            .expect("turn status and error message");
        let request = server_thread.join().expect("server thread");
        assert_eq!(
            (request, turn),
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
                Some((
                    "failed".to_string(),
                    Some("Synthetic generation failure.".to_string()),
                )),
            ),
        );
    }

    fn thread_started_message() -> Message {
        Message::Text(
            json!({
                "method": "thread/started",
                "params": {"thread": {
                    "id": "thread-a",
                    "cwd": "/workspace/project-a",
                    "parentThreadId": null,
                }},
            })
            .to_string()
            .into(),
        )
    }

    #[rstest]
    #[case::would_block(std::io::ErrorKind::WouldBlock)]
    #[case::timed_out(std::io::ErrorKind::TimedOut)]
    fn reports_socket_read_timeout_with_the_wait_duration(#[case] error_kind: std::io::ErrorKind) {
        let actual = wait_for_thread_started_with_reader(
            |_| {
                thread_started_read(Err(tungstenite::Error::Io(std::io::Error::from(
                    error_kind,
                ))))
            },
            Path::new("/workspace/project-a"),
            DEFAULT_THREAD_STARTED_TIMEOUT,
        );

        assert_eq!(
            actual.map_err(|error| error.to_string()),
            Err("timed out waiting for Codex app-server `thread/started` notification after 600 seconds".to_string()),
        );
    }

    #[test]
    fn builds_initialize_request() {
        assert_eq!(
            initialize_request().payload,
            json!({
                "id": 1,
                "method": "initialize",
                "params": {
                    "clientInfo": {
                        "name": "armyknife",
                        "title": "armyknife",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                    "capabilities": {
                        "experimentalApi": true,
                    },
                },
            }),
        );
    }

    #[rstest]
    #[case::without_effort(
        None,
        json!({
            "id": TURN_START_REQUEST_ID,
            "method": "turn/start",
            "params": {
                "threadId": "thread-a",
                "clientUserMessageId": "message-a",
                "input": [{
                    "type": "text",
                    "text": "hello there",
                    "textElements": [],
                }],
            },
        })
    )]
    #[case::with_effort(
        Some(ReasoningEffort::Max),
        json!({
            "id": TURN_START_REQUEST_ID,
            "method": "turn/start",
            "params": {
                "threadId": "thread-a",
                "clientUserMessageId": "message-a",
                "input": [{
                    "type": "text",
                    "text": "hello there",
                    "textElements": [],
                }],
                "effort": "max",
            },
        })
    )]
    #[case::persistent_effort(
        Some(ReasoningEffort::Persistent),
        json!({
            "id": TURN_START_REQUEST_ID,
            "method": "turn/start",
            "params": {
                "threadId": "thread-a",
                "clientUserMessageId": "message-a",
                "input": [{
                    "type": "text",
                    "text": "hello there",
                    "textElements": [],
                }],
                "effort": "persistent",
            },
        })
    )]
    fn builds_turn_start_request(#[case] effort: Option<ReasoningEffort>, #[case] expected: Value) {
        assert_eq!(
            turn_start_request("thread-a", "hello there", effort, "message-a").payload,
            expected,
        );
    }

    #[rstest]
    #[case::matching_top_level_thread(
        json!({
            "method": "thread/started",
            "params": {"thread": {
                "id": "thread-a",
                "cwd": "/workspace/project-a",
                "parentThreadId": null,
                "status": {"type": "idle"},
            }},
        }),
        Some("thread-a")
    )]
    #[case::matching_thread_without_parent_field(
        json!({
            "method": "thread/started",
            "params": {"thread": {
                "id": "thread-a",
                "cwd": "/workspace/project-a",
            }},
        }),
        Some("thread-a")
    )]
    #[case::different_cwd(
        json!({
            "method": "thread/started",
            "params": {"thread": {
                "id": "thread-b",
                "cwd": "/workspace/project-b",
                "parentThreadId": null,
            }},
        }),
        None
    )]
    #[case::subagent_thread(
        json!({
            "method": "thread/started",
            "params": {"thread": {
                "id": "thread-child",
                "cwd": "/workspace/project-a",
                "parentThreadId": "thread-parent",
            }},
        }),
        None
    )]
    #[case::different_notification(
        json!({
            "method": "turn/started",
            "params": {"thread": {
                "id": "thread-a",
                "cwd": "/workspace/project-a",
                "parentThreadId": null,
            }},
        }),
        None
    )]
    #[case::missing_thread(json!({"method": "thread/started", "params": {}}), None)]
    fn selects_started_top_level_thread_in_cwd(
        #[case] notification: Value,
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(
            thread_started_id(&notification, Path::new("/workspace/project-a")),
            expected.map(str::to_string),
        );
    }

    #[test]
    fn waits_through_unrelated_notifications_for_started_thread() {
        let mut messages = [
            json!({"method": "turn/started", "params": {}}),
            json!({
                "method": "thread/started",
                "params": {"thread": {
                    "id": "thread-b",
                    "cwd": "/workspace/project-b",
                    "parentThreadId": null,
                }},
            }),
            json!({
                "method": "thread/started",
                "params": {"thread": {
                    "id": "thread-a",
                    "cwd": "/workspace/project-a",
                    "parentThreadId": null,
                }},
            }),
        ]
        .into_iter()
        .map(|value| Ok(Message::Text(value.to_string().into())));

        let actual = wait_for_thread_started(
            || {
                messages
                    .next()
                    .unwrap_or_else(|| Err(tungstenite::Error::ConnectionClosed))
            },
            Path::new("/workspace/project-a"),
        );

        assert_eq!(
            actual.map_err(|error| error.to_string()),
            Ok("thread-a".to_string())
        );
    }

    #[test]
    fn waits_for_started_thread_after_interrupted_read() {
        let mut messages = [
            Err(tungstenite::Error::Io(std::io::Error::from(
                std::io::ErrorKind::Interrupted,
            ))),
            Ok(Message::Text(
                json!({
                    "method": "thread/started",
                    "params": {"thread": {
                        "id": "thread-a",
                        "cwd": "/workspace/project-a",
                        "parentThreadId": null,
                    }},
                })
                .to_string()
                .into(),
            )),
        ]
        .into_iter();

        let actual = wait_for_thread_started(
            || {
                messages
                    .next()
                    .unwrap_or_else(|| Err(tungstenite::Error::ConnectionClosed))
            },
            Path::new("/workspace/project-a"),
        );

        assert_eq!(
            actual.map_err(|error| error.to_string()),
            Ok("thread-a".to_string())
        );
    }

    #[rstest]
    #[case::closed(
        Message::Close(None),
        "Codex app-server closed while waiting for `thread/started`: None"
    )]
    #[case::invalid_json(
        Message::Text("not-json".into()),
        "invalid JSON in `thread/started` notification"
    )]
    fn reports_thread_notification_read_failure(#[case] message: Message, #[case] expected: &str) {
        let actual =
            wait_for_thread_started(|| Ok(message.clone()), Path::new("/workspace/project-a"));

        assert_eq!(
            actual.map_err(|error| error.to_string()),
            Err(expected.to_string())
        );
    }

    #[test]
    fn start_turn_uses_a_fresh_response_timeout() -> anyhow::Result<()> {
        let (mut client, mut server_socket) = connected_client_and_server()?;
        // Sent before spawning the server, so its scheduling delay does not count against the wait.
        server_socket.send(thread_started_message())?;
        let server = std::thread::spawn(move || -> anyhow::Result<(Value, Value, Value, Value)> {
            let mut socket = server_socket;
            let Message::Text(request) = socket.read()? else {
                return Err(anyhow!("Codex app-server received a non-text request"));
            };
            let snapshot_request: Value = serde_json::from_str(&request)?;
            socket.send(Message::Text(
                json!({
                    "id": 2,
                    "result": {"data": []},
                })
                .to_string()
                .into(),
            ))?;
            let Message::Text(request) = socket.read()? else {
                return Err(anyhow!("Codex app-server received a non-text request"));
            };
            let request: Value = serde_json::from_str(&request)?;
            let client_user_message_id = request
                .pointer("/params/clientUserMessageId")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("turn/start did not include a client user message ID"))?
                .to_owned();
            uuid::Uuid::parse_str(&client_user_message_id)
                .context("turn/start client user message ID was not a UUID")?;
            std::thread::sleep(Duration::from_millis(350));
            socket.send(Message::Text(
                json!({
                    "id": TURN_START_REQUEST_ID,
                    "result": {"turn": {"id": "turn-a", "status": "inProgress"}},
                })
                .to_string()
                .into(),
            ))?;
            let Message::Text(resume_request) = socket.read()? else {
                return Err(anyhow!("Codex app-server received a non-text request"));
            };
            let resume_request = serde_json::from_str(&resume_request)?;
            socket.send(Message::Text(
                json!({
                    "id": delivery::THREAD_RESUME_REQUEST_ID,
                    "result": {"thread": {}},
                })
                .to_string()
                .into(),
            ))?;
            let Message::Text(turns_request) = socket.read()? else {
                return Err(anyhow!("Codex app-server received a non-text request"));
            };
            let turns_request = serde_json::from_str(&turns_request)?;
            socket.send(Message::Text(
                json!({
                    "id": delivery::THREAD_TURNS_LIST_REQUEST_ID,
                    "result": {"data": [{
                        "id": "turn-a",
                        "status": "inProgress",
                        "items": [{
                            "type": "userMessage",
                            "clientId": client_user_message_id,
                        }],
                    }]},
                })
                .to_string()
                .into(),
            ))?;
            Ok((snapshot_request, request, resume_request, turns_request))
        });
        let thread_id = client.wait_for_thread_started_with_timeout(
            Path::new("/workspace/project-a"),
            Duration::from_millis(250),
        )?;

        let result = client
            .start_turn(&thread_id, "hello there", None)
            .map_err(|error| error.to_string());
        let (snapshot_request, request, resume_request, turns_request) =
            join_server(&client.socket, &result, server)?;
        let mut normalized_request = request;
        normalized_request["params"]["clientUserMessageId"] = json!("message-a");
        let actual = (
            thread_id,
            result,
            snapshot_request,
            normalized_request,
            resume_request,
            turns_request,
            client.socket.get_ref().read_timeout()?,
        );

        assert_eq!(
            actual,
            (
                "thread-a".to_string(),
                Ok(()),
                json!({
                    "id": 2,
                    "method": "thread/turns/list",
                    "params": {
                        "threadId": "thread-a",
                        "limit": 5,
                        "sortDirection": "desc",
                        "itemsView": "full",
                    },
                }),
                json!({
                    "id": TURN_START_REQUEST_ID,
                    "method": "turn/start",
                    "params": {
                        "threadId": "thread-a",
                        "clientUserMessageId": "message-a",
                        "input": [{
                            "type": "text",
                            "text": "hello there",
                            "textElements": [],
                        }],
                    },
                }),
                json!({
                    "id": delivery::THREAD_RESUME_REQUEST_ID,
                    "method": "thread/resume",
                    "params": {"threadId": "thread-a", "excludeTurns": true},
                }),
                json!({
                    "id": delivery::THREAD_TURNS_LIST_REQUEST_ID,
                    "method": "thread/turns/list",
                    "params": {
                        "threadId": "thread-a",
                        "limit": 5,
                        "sortDirection": "desc",
                        "itemsView": "full",
                    },
                }),
                Some(Duration::from_secs(30)),
            ),
        );
        Ok(())
    }

    #[test]
    fn start_turn_failure_closes_the_server_connection_before_joining() -> anyhow::Result<()> {
        let (mut client, server_socket) = connected_client_and_server()?;
        server_socket
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(2)))?;
        let server = std::thread::spawn(move || -> anyhow::Result<(Value, Value, bool)> {
            let mut socket = server_socket;
            let Message::Text(snapshot_request) = socket.read()? else {
                return Err(anyhow!("Codex app-server received a non-text request"));
            };
            let snapshot_request = serde_json::from_str(&snapshot_request)?;
            socket.send(Message::Text(
                json!({
                    "id": 2,
                    "result": {"data": []},
                })
                .to_string()
                .into(),
            ))?;
            let Message::Text(turn_start_request) = socket.read()? else {
                return Err(anyhow!("Codex app-server received a non-text request"));
            };
            let mut turn_start_request: Value = serde_json::from_str(&turn_start_request)?;
            turn_start_request["params"]["clientUserMessageId"] = json!("message-a");
            socket.send(Message::Text(
                json!({
                    "id": TURN_START_REQUEST_ID,
                    "error": {"code": -1, "message": "turn rejected"},
                })
                .to_string()
                .into(),
            ))?;
            let client_closed = match socket.read() {
                Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                    true
                }
                Err(tungstenite::Error::Io(error))
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset
                    ) =>
                {
                    true
                }
                Err(tungstenite::Error::Protocol(
                    tungstenite::error::ProtocolError::ResetWithoutClosingHandshake,
                )) => true,
                Ok(_) => false,
                Err(error) => return Err(error.into()),
            };
            Ok((snapshot_request, turn_start_request, client_closed))
        });

        let result = client
            .start_turn("thread-a", "hello there", None)
            .map_err(|error| error.to_string());
        let server_result =
            join_server(&client.socket, &result, server).map_err(|error| format!("{error:#}"));

        assert_eq!(
            (result, server_result),
            (
                Err("Codex app-server did not deliver the message: Codex app-server `turn/start` failed: turn rejected (code -1)".to_string()),
                Ok((
                    json!({
                        "id": 2,
                        "method": "thread/turns/list",
                        "params": {
                            "threadId": "thread-a",
                            "limit": 5,
                            "sortDirection": "desc",
                            "itemsView": "full",
                        },
                    }),
                    json!({
                        "id": TURN_START_REQUEST_ID,
                        "method": "turn/start",
                        "params": {
                            "threadId": "thread-a",
                            "clientUserMessageId": "message-a",
                            "input": [{
                                "type": "text",
                                "text": "hello there",
                                "textElements": [],
                            }],
                        },
                    }),
                    true,
                )),
            ),
        );
        Ok(())
    }

    #[test]
    fn uses_extended_default_thread_started_timeout() -> anyhow::Result<()> {
        let (mut client, mut server) = connected_client_and_server()?;
        server.send(thread_started_message())?;
        let thread_id = client
            .wait_for_thread_started(Path::new("/workspace/project-a"))
            .map_err(|error| error.to_string());
        let timeout_seconds = client
            .socket
            .get_ref()
            .read_timeout()?
            .map(|timeout| timeout.as_secs() + if timeout.subsec_nanos() == 0 { 0 } else { 1 });

        assert_eq!(
            (thread_id, timeout_seconds),
            (Ok("thread-a".to_string()), Some(600)),
        );
        Ok(())
    }

    #[rstest]
    #[case::explicit_codex_home(
        Some("/tmp/codex-home"),
        Some("/tmp/home"),
        Ok(PathBuf::from("/tmp/codex-home/app-server-control/app-server-control.sock"))
    )]
    #[case::default_codex_home(
        None,
        Some("/tmp/home"),
        Ok(PathBuf::from("/tmp/home/.codex/app-server-control/app-server-control.sock"))
    )]
    #[case::empty_codex_home(
        Some(""),
        Some("/tmp/home"),
        Ok(PathBuf::from("/tmp/home/.codex/app-server-control/app-server-control.sock"))
    )]
    #[case::missing_home(
        None,
        None,
        Err("could not determine CODEX_HOME for the app-server control socket")
    )]
    fn resolves_control_socket_path(
        #[case] codex_home: Option<&str>,
        #[case] home: Option<&str>,
        #[case] expected: std::result::Result<PathBuf, &str>,
    ) {
        let actual = temp_env::with_vars(
            [("CODEX_HOME", codex_home), ("HOME", home)],
            control_socket_path,
        );
        assert_eq!(
            actual.map_err(|error| error.to_string()),
            expected.map_err(str::to_string),
        );
    }
}
