use std::path::PathBuf;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, Response, StatusCode};
use indoc::indoc;
use rstest::rstest;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::super::CommandResult;
use super::{
    ActionContext, action_context, normalized_queued_prompts, post, response_snapshot, session,
};
use crate::commands::agent::store;
use crate::commands::agent::types::{Engine, Session, SessionStatus};

#[path = "command_handover.rs"]
mod command_handover;

#[path = "command_todos.rs"]
mod command_todos;

fn save_command_session(context: &ActionContext, message: &str) -> Session {
    let transcript_path = context.temp_dir.path().join("transcript.jsonl");
    let record = json!({
        "type": "assistant",
        "message": {"content": [{"type": "text", "text": message}]},
    });
    std::fs::write(&transcript_path, record.to_string()).unwrap();
    let mut session = session("sample-session");
    session.engine = Engine::Codex;
    session.cwd = PathBuf::from(context.temp_dir.path());
    session.transcript_path = Some(transcript_path);
    context.save_session(&session);
    session
}

async fn response_parts(response: Response<Body>) -> (StatusCode, Value) {
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

/// Starts a command and returns the URI of its run.
async fn start_command(router: &Router, body: Value) -> String {
    let response = router
        .clone()
        .oneshot(post("/sessions/sample-session/commands/execute", body))
        .await
        .unwrap();
    let (status, body) = response_parts(response).await;
    let run_id = body["runId"].as_str().unwrap_or_default().to_string();
    assert_eq!((status, body), (StatusCode::OK, json!({"runId": run_id})));
    format!("/sessions/sample-session/commands/runs/{run_id}")
}

async fn get_run(router: &Router, uri: &str) -> Response<Body> {
    let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
    router.clone().oneshot(request).await.unwrap()
}

/// Waits for the run to finish, so that the snapshot holds every call it made.
async fn execute_and_wait(router: &Router, context: &ActionContext, body: Value) -> Value {
    let uri = start_command(router, body).await;
    response_snapshot(get_run(router, &uri).await, context).await
}

fn printf_safe_request() -> Value {
    json!({
        "messageText": "Run `! printf safe` now.",
        "commands": ["printf safe"],
    })
}

fn message_calls(context: &ActionContext) -> usize {
    let calls = context.runtime.calls.lock().unwrap();
    calls
        .iter()
        .filter(|call| call["kind"] == "message")
        .count()
}

#[rstest]
#[tokio::test]
async fn command_preview_shows_cwd_only_for_a_transcript_command(action_context: ActionContext) {
    let transcript_path = action_context.temp_dir.path().join("transcript.jsonl");
    std::fs::write(
        &transcript_path,
        r#"{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Run `! printf safe` now."}]}}"#,
    )
    .unwrap();
    let mut session = session("sample-session");
    session.engine = Engine::Codex;
    session.cwd = action_context.temp_dir.path().join("workspace");
    session.transcript_path = Some(transcript_path);
    std::fs::create_dir(&session.cwd).unwrap();
    action_context.save_session(&session);

    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/commands/preview",
            json!({
                "messageText": "Run `! printf safe` now.",
                "commands": ["printf safe"],
            }),
        ))
        .await
        .unwrap();
    let body = response_snapshot(response, &action_context).await;

    assert_eq!(
        body,
        json!({
            "status": StatusCode::OK.as_u16(),
            "body": {"cwd": session.cwd.display().to_string()},
            "calls": [],
        }),
    );
}

#[rstest]
#[tokio::test]
async fn command_from_a_todo_body_can_be_previewed_and_executed(action_context: ActionContext) {
    let detail = "Check `! printf safe`.";
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    let transcript_path = action_context.temp_dir.path().join("transcript.jsonl");
    std::fs::write(
        &transcript_path,
        r#"{"type":"assistant","timestamp":"2026-06-01T12:00:00Z","message":{"content":[{"type":"text","text":"The task is recorded."}]}}"#,
    )
    .unwrap();
    let mut session = session("sample-session");
    session.engine = Engine::Claude;
    session.cwd = action_context.temp_dir.path().to_path_buf();
    session.transcript_path = Some(transcript_path);
    action_context.save_session(&session);
    store::add_agent_todo_in(
        &sessions_dir,
        "sample-session",
        "Review the output",
        Some(detail),
        false,
    )
    .unwrap();

    let loader_sessions_dir = sessions_dir.clone();
    let loaders = super::empty_message_loaders().with_todo_loader(move |session_id| {
        store::agent_todos_from(&loader_sessions_dir, session_id)
    });
    let router = action_context
        .router_with_loaders_and_proposal_answer_locks(loaders)
        .0;
    let request_body = json!({
        "messageText": detail,
        "commands": ["printf safe"],
    });
    let preview = response_snapshot(
        router
            .clone()
            .oneshot(post(
                "/sessions/sample-session/commands/preview",
                request_body.clone(),
            ))
            .await
            .unwrap(),
        &action_context,
    )
    .await;
    let execution = execute_and_wait(&router, &action_context, request_body).await;
    let cwd = action_context.temp_dir.path().display().to_string();
    let expected_message = indoc! {r#"
        Command exited with code 0 in {cwd}.

        Command:
        ```
        $ printf safe
        ```

        Output:
        ```
        fixture output
        ```
    "#}
    .replace("{cwd}", &cwd);
    let expected_script = indoc! {r#"
        set +e
        __armyknife_bang_exit_code=0
        printf safe
        __armyknife_bang_command_exit_code=$?
        if [ "$__armyknife_bang_command_exit_code" -ne 0 ] && [ "$__armyknife_bang_exit_code" -eq 0 ]; then __armyknife_bang_exit_code=$__armyknife_bang_command_exit_code; fi
        exit "$__armyknife_bang_exit_code"
    "#}
    .trim();

    assert_eq!(
        (preview, execution),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "cwd": cwd },
                "calls": [],
            }),
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "status": "finished", "exitCode": 0, "succeeded": true, "timedOut": false },
                "calls": [
                    {
                        "kind": "execute-command", "timeoutSeconds": null,
                        "cwd": action_context.temp_dir.path(),
                        "command": expected_script,
                    },
                    {
                        "kind": "message",
                        "sessionId": "sample-session",
                        "content": expected_message.trim_end(),
                    },
                ],
            }),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn command_result_names_a_directory_under_home_from_the_home(action_context: ActionContext) {
    let mut session = save_command_session(&action_context, "Run `! printf safe` now.");
    let home = action_context.temp_dir.path().to_path_buf();
    session.cwd = home.join("workspace");
    std::fs::create_dir(&session.cwd).unwrap();
    action_context.save_session(&session);
    let router = action_context.router();

    temp_env::async_with_vars([("HOME", Some(home.as_os_str()))], async {
        execute_and_wait(&router, &action_context, printf_safe_request()).await
    })
    .await;

    let messages: Vec<Value> = action_context
        .runtime
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|call| call["kind"] == "message")
        .map(|call| call["content"].clone())
        .collect();
    assert_eq!(
        messages,
        vec![json!(indoc! {"
            Command exited with code 0 in ~/workspace.

            Command:
            ```
            $ printf safe
            ```

            Output:
            ```
            fixture output
            ```"})],
    );
}

#[rstest]
#[case::indented_bang_line("    ! printf safe", "printf safe")]
#[case::unmarked_block_in_nested_list(
    indoc! {"
        - step

              ```
              printf first
              printf second
              ```
    "}.trim_end(),
    indoc! {"
        printf first
        printf second
    "}
)]
#[tokio::test]
async fn command_preview_accepts_commands_in_code(
    #[case] message: &str,
    #[case] command: &str,
    action_context: ActionContext,
) {
    let session = save_command_session(&action_context, message);

    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/commands/preview",
            json!({
                "messageText": message,
                "commands": [command],
            }),
        ))
        .await
        .unwrap();
    let body = response_snapshot(response, &action_context).await;

    assert_eq!(
        body,
        json!({
            "status": StatusCode::OK.as_u16(),
            "body": {"cwd": session.cwd.display().to_string()},
            "calls": [],
        }),
    );
}

#[rstest]
#[case::message_absent_from_the_conversation("Run `! printf unsafe` now.")]
#[case::command_absent_from_the_message("Run `! printf safe` now.")]
#[tokio::test]
async fn command_execution_rejects_commands_absent_from_todos_and_transcript(
    #[case] message_text: &str,
    action_context: ActionContext,
) {
    let transcript_path = action_context.temp_dir.path().join("transcript.jsonl");
    std::fs::write(
        &transcript_path,
        r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Run `! printf safe` now."}]}}"#,
    )
    .unwrap();
    let mut session = session("sample-session");
    session.engine = Engine::Codex;
    session.cwd = PathBuf::from(action_context.temp_dir.path());
    session.transcript_path = Some(transcript_path);
    action_context.save_session(&session);

    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/commands/execute",
            json!({
                "messageText": message_text,
                "commands": ["printf unsafe"],
            }),
        ))
        .await
        .unwrap();
    let body = response_snapshot(response, &action_context).await;

    assert_eq!(
        body,
        json!({
            "status": StatusCode::CONFLICT.as_u16(),
            "body": {"error": "the selected command is not present in the session conversation"},
            "calls": [],
        }),
    );
}

#[rstest]
#[tokio::test]
async fn command_execution_rejects_ended_sessions(action_context: ActionContext) {
    let message = "Run `! printf safe` now.";
    let mut session = save_command_session(&action_context, message);
    session.status = SessionStatus::Ended;
    action_context.save_session(&session);

    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/commands/execute",
            json!({
                "messageText": message,
                "commands": ["printf safe"],
            }),
        ))
        .await
        .unwrap();
    let body = response_snapshot(response, &action_context).await;

    assert_eq!(
        body,
        json!({
            "status": StatusCode::CONFLICT.as_u16(),
            "body": {"error": "session has ended"},
            "calls": [],
        }),
    );
}

#[rstest]
#[tokio::test]
async fn concurrent_identical_commands_execute_only_once(action_context: ActionContext) {
    let message = "Run `! printf safe` now.";
    save_command_session(&action_context, message);
    let router = action_context.router();
    let (command_started, release_command) = action_context.block_next_command();
    let uri = start_command(&router, printf_safe_request()).await;
    command_started.await.unwrap();

    let second = router
        .clone()
        .oneshot(post(
            "/sessions/sample-session/commands/execute",
            printf_safe_request(),
        ))
        .await
        .unwrap();
    let second = response_snapshot(second, &action_context).await;
    let _ = release_command.send(());
    let first = response_snapshot(get_run(&router, &uri).await, &action_context).await;
    let cwd = action_context.temp_dir.path().display().to_string();
    let expected_message = indoc! {r#"
        Command exited with code 0 in {cwd}.

        Command:
        ```
        $ printf safe
        ```

        Output:
        ```
        fixture output
        ```
    "#}
    .replace("{cwd}", &cwd);

    assert_eq!(
        (second, first),
        (
            json!({
                "status": StatusCode::CONFLICT.as_u16(),
                "body": {"error": "this command is already running"},
                "calls": [
                    json!({
                        "kind": "execute-command", "timeoutSeconds": null,
                        "cwd": action_context.temp_dir.path(),
                        "command": indoc! {r#"
                            set +e
                            __armyknife_bang_exit_code=0
                            printf safe
                            __armyknife_bang_command_exit_code=$?
                            if [ "$__armyknife_bang_command_exit_code" -ne 0 ] && [ "$__armyknife_bang_exit_code" -eq 0 ]; then __armyknife_bang_exit_code=$__armyknife_bang_command_exit_code; fi
                            exit "$__armyknife_bang_exit_code"
                        "#}
                        .trim_end(),
                    }),
                ],
            }),
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": {"status": "finished", "exitCode": 0, "succeeded": true, "timedOut": false},
                "calls": [
                    json!({
                        "kind": "execute-command", "timeoutSeconds": null,
                        "cwd": action_context.temp_dir.path(),
                        "command": indoc! {r#"
                            set +e
                            __armyknife_bang_exit_code=0
                            printf safe
                            __armyknife_bang_command_exit_code=$?
                            if [ "$__armyknife_bang_command_exit_code" -ne 0 ] && [ "$__armyknife_bang_exit_code" -eq 0 ]; then __armyknife_bang_exit_code=$__armyknife_bang_command_exit_code; fi
                            exit "$__armyknife_bang_exit_code"
                        "#}
                        .trim_end(),
                    }),
                    json!({
                        "kind": "message",
                        "sessionId": "sample-session",
                        "content": expected_message.trim_end(),
                    }),
                ],
            }),
        ),
    );
}

#[rstest]
#[case::claude(Engine::Claude)]
#[case::codex(Engine::Codex)]
#[tokio::test]
async fn command_execution_returns_output_to_the_session(
    #[case] engine: Engine,
    action_context: ActionContext,
) {
    let transcript_path = action_context.temp_dir.path().join("transcript.jsonl");
    let message = indoc! {"
        ```sh
        ! printf safe
        ```
    "}
    .trim_end();
    let record = json!({
        "type": "assistant",
        "message": {"content": [{"type": "text", "text": message}]},
    });
    std::fs::write(&transcript_path, record.to_string()).unwrap();
    let mut session = session("sample-session");
    session.engine = engine;
    session.cwd = PathBuf::from(action_context.temp_dir.path());
    session.transcript_path = Some(transcript_path);
    action_context.save_session(&session);

    let body = execute_and_wait(
        &action_context.router(),
        &action_context,
        json!({
            "messageText": message,
            "commands": ["printf safe"],
        }),
    )
    .await;
    let has_marker = crate::commands::agent::store::watch_web_user_marker_from(
        &action_context.temp_dir.path().join("sessions"),
        "sample-session",
    )
    .unwrap()
    .is_some();
    let cwd = action_context.temp_dir.path().display().to_string();
    let expected_message = indoc! {r#"
        Command exited with code 0 in {cwd}.

        Command:
        ```
        $ printf safe
        ```

        Output:
        ```
        fixture output
        ```
    "#}
    .replace("{cwd}", &cwd);

    assert_eq!(
        (body, has_marker),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": {"status": "finished", "exitCode": 0, "succeeded": true, "timedOut": false},
                "calls": [
                    json!({
                        "kind": "execute-command", "timeoutSeconds": null,
                        "cwd": action_context.temp_dir.path(),
                        "command": indoc::indoc! {"
                            set +e
                            __armyknife_bang_exit_code=0
                            printf safe
                            __armyknife_bang_command_exit_code=$?
                            if [ \"$__armyknife_bang_command_exit_code\" -ne 0 ] && [ \"$__armyknife_bang_exit_code\" -eq 0 ]; then __armyknife_bang_exit_code=$__armyknife_bang_command_exit_code; fi
                            exit \"$__armyknife_bang_exit_code\"
                        "}
                        .trim_end(),
                    }),
                    json!({
                        "kind": "message",
                        "sessionId": "sample-session",
                        "content": expected_message.trim_end(),
                    }),
                ],
            }),
            engine == Engine::Claude,
        ),
    );
}

#[rstest]
#[tokio::test]
async fn command_execution_delivers_output_when_queue_storage_fails(action_context: ActionContext) {
    let message = "Run `! printf safe` now.";
    let session = save_command_session(&action_context, message);
    let database = rusqlite::Connection::open(
        action_context
            .temp_dir
            .path()
            .join("sessions")
            .join("sessions.db"),
    )
    .unwrap();
    database
        .execute_batch(
            "CREATE TRIGGER fail_watch_web_queued_prompt_insert
             BEFORE INSERT ON watch_web_queued_prompt
             BEGIN
                 SELECT RAISE(FAIL, 'queue unavailable');
             END;",
        )
        .unwrap();
    drop(database);

    let body = execute_and_wait(
        &action_context.router(),
        &action_context,
        printf_safe_request(),
    )
    .await;
    let queued_prompts = normalized_queued_prompts(&action_context, "sample-session", None);
    let cwd = action_context.temp_dir.path().display().to_string();
    let expected_message = indoc! {r#"
        Command exited with code 0 in {cwd}.

        Command:
        ```
        $ printf safe
        ```

        Output:
        ```
        fixture output
        ```
    "#}
    .replace("{cwd}", &cwd);

    assert_eq!(
        (body, queued_prompts),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": {"status": "finished", "exitCode": 0, "succeeded": true, "timedOut": false},
                "calls": [
                    json!({
                        "kind": "execute-command", "timeoutSeconds": null,
                        "cwd": session.cwd,
                        "command": indoc! {r#"
                            set +e
                            __armyknife_bang_exit_code=0
                            printf safe
                            __armyknife_bang_command_exit_code=$?
                            if [ "$__armyknife_bang_command_exit_code" -ne 0 ] && [ "$__armyknife_bang_exit_code" -eq 0 ]; then __armyknife_bang_exit_code=$__armyknife_bang_command_exit_code; fi
                            exit "$__armyknife_bang_exit_code"
                        "#}
                        .trim_end(),
                    }),
                    json!({
                        "kind": "message",
                        "sessionId": "sample-session",
                        "content": expected_message.trim_end(),
                    }),
                ],
            }),
            json!([]),
        ),
    );
}

#[rstest]
#[case::partial_output("partial output", "partial output")]
#[case::no_output("", "(empty)")]
#[tokio::test]
async fn failed_command_sends_its_output_and_exit_code(
    #[case] output: &str,
    #[case] output_block: &str,
    action_context: ActionContext,
) {
    let transcript_path = action_context.temp_dir.path().join("transcript.jsonl");
    let message = "Run `! printf safe` now.";
    let record = json!({
        "type": "assistant",
        "message": {"content": [{"type": "text", "text": message}]},
    });
    std::fs::write(&transcript_path, record.to_string()).unwrap();
    let mut session = session("sample-session");
    session.engine = Engine::Codex;
    session.cwd = PathBuf::from(action_context.temp_dir.path());
    session.transcript_path = Some(transcript_path);
    action_context.save_session(&session);
    action_context.set_command_result(CommandResult {
        exit_code: 124,
        output: output.to_string(),
        timed_out: false,
    });

    let body = execute_and_wait(
        &action_context.router(),
        &action_context,
        printf_safe_request(),
    )
    .await;
    let cwd = action_context.temp_dir.path().display().to_string();
    let expected_message = indoc! {r#"
        Command exited with code 124 in {cwd}.

        Command:
        ```
        $ printf safe
        ```

        Output:
        ```
        {output}
        ```
    "#}
    .replace("{cwd}", &cwd)
    .replace("{output}", output_block);

    assert_eq!(
        body,
        json!({
            "status": StatusCode::OK.as_u16(),
            "body": {"status": "finished", "exitCode": 124, "succeeded": false, "timedOut": false},
            "calls": [
                json!({
                    "kind": "execute-command", "timeoutSeconds": null,
                    "cwd": action_context.temp_dir.path(),
                    "command": indoc! {r#"
                        set +e
                        __armyknife_bang_exit_code=0
                        printf safe
                        __armyknife_bang_command_exit_code=$?
                        if [ "$__armyknife_bang_command_exit_code" -ne 0 ] && [ "$__armyknife_bang_exit_code" -eq 0 ]; then __armyknife_bang_exit_code=$__armyknife_bang_command_exit_code; fi
                        exit "$__armyknife_bang_exit_code"
                    "#}
                    .trim_end(),
                }),
                json!({
                    "kind": "message",
                    "sessionId": "sample-session",
                    "content": expected_message.trim_end(),
                }),
            ],
        }),
    );
}

#[rstest]
#[tokio::test]
async fn run_status_reports_running_after_waiting_twenty_seconds(action_context: ActionContext) {
    save_command_session(&action_context, "Run `! printf safe` now.");
    let router = action_context.router();
    let (command_started, release_command) = action_context.block_next_command();
    let uri = start_command(&router, printf_safe_request()).await;
    command_started.await.unwrap();

    tokio::time::pause();
    let before = tokio::time::Instant::now();
    let response = response_parts(get_run(&router, &uri).await).await;
    let waited = before.elapsed().as_secs();
    let _ = release_command.send(());

    assert_eq!(
        (waited, response),
        (20, (StatusCode::OK, json!({"status": "running"}))),
    );
}

#[rstest]
#[tokio::test]
async fn restart_signal_ends_the_output_stream(mut action_context: ActionContext) {
    let (restart, restart_shutdown) = tokio::sync::watch::channel(false);
    action_context.restart_shutdown = Some(restart_shutdown);
    let router = action_context.router();
    let response = get_run(&router, "/sessions/sample-session/commands/output/events").await;
    let status = response.status();
    let content_type = response.headers()["content-type"].clone();

    restart.send_replace(true);
    let body = tokio::time::timeout(
        Duration::from_secs(5),
        to_bytes(response.into_body(), usize::MAX),
    )
    .await
    .expect("the stream should end")
    .unwrap();

    assert_eq!(
        (status, content_type.to_str().unwrap(), body.as_ref()),
        (StatusCode::OK, "text/event-stream", b"".as_slice()),
    );
}

#[rstest]
#[tokio::test]
async fn restart_signal_ends_a_waiting_run_status_request(mut action_context: ActionContext) {
    let (restart, restart_shutdown) = tokio::sync::watch::channel(false);
    action_context.restart_shutdown = Some(restart_shutdown);
    save_command_session(&action_context, "Run `! printf safe` now.");
    let router = action_context.router();
    let (command_started, release_command) = action_context.block_next_command();
    let uri = start_command(&router, printf_safe_request()).await;
    command_started.await.unwrap();

    tokio::time::pause();
    let before = tokio::time::Instant::now();
    restart.send_replace(true);
    let response = response_parts(get_run(&router, &uri).await).await;
    let waited = before.elapsed().as_secs();
    let _ = release_command.send(());

    assert_eq!(
        (waited, response),
        (0, (StatusCode::OK, json!({"status": "running"}))),
    );
}

#[rstest]
#[tokio::test]
async fn result_is_delivered_once_when_the_client_disconnects(action_context: ActionContext) {
    save_command_session(&action_context, "Run `! printf safe` now.");
    let router = action_context.router();
    let (command_started, release_command) = action_context.block_next_command();
    let uri = start_command(&router, printf_safe_request()).await;
    command_started.await.unwrap();

    let request = Request::builder().uri(&uri).body(Body::empty()).unwrap();
    let waiting_client = tokio::spawn(router.clone().oneshot(request));
    tokio::task::yield_now().await;
    waiting_client.abort();
    let _ = release_command.send(());
    action_context.command_runs.close_for_handover().await;

    assert_eq!(message_calls(&action_context), 1);
}

/// The list of running commands, with the values that differ on every run replaced.
fn running_commands(context: &ActionContext) -> Value {
    let running = context.command_runs.subscribe().borrow().clone();
    let mut running = serde_json::to_value(running).unwrap();
    for run in running.as_array_mut().unwrap() {
        run["runId"] = json!("[run id]");
        run["startedAt"] = json!(run["startedAt"].as_i64().is_some_and(|at| at > 0));
    }
    running
}

#[rstest]
#[tokio::test]
async fn a_command_is_listed_while_it_runs(action_context: ActionContext) {
    let mut session = save_command_session(&action_context, "Run `! printf safe` now.");
    session.label = Some("Sample session".to_string());
    action_context.save_session(&session);
    let router = action_context.router();
    let (command_started, release_command) = action_context.block_next_command();
    let uri = start_command(&router, printf_safe_request()).await;
    command_started.await.unwrap();

    let while_running = running_commands(&action_context);
    let _ = release_command.send(());
    get_run(&router, &uri).await;
    // The run leaves the list after its result is published.
    let mut running = action_context.command_runs.subscribe();
    tokio::time::timeout(Duration::from_secs(5), running.wait_for(Vec::is_empty))
        .await
        .unwrap()
        .unwrap();

    assert_eq!(
        while_running,
        json!([{
            "runId": "[run id]",
            "sessionId": "sample-session",
            "sessionTitle": "Sample session",
            "messageText": "Run `! printf safe` now.",
            "commands": ["printf safe"],
            "startedAt": true,
            "cancelling": false,
        }]),
    );
}

#[rstest]
#[tokio::test]
async fn restart_waits_for_a_command_without_a_shell_and_then_refuses_new_ones(
    action_context: ActionContext,
) {
    save_command_session(&action_context, "Run `! printf safe` now.");
    let router = action_context.router();
    let (command_started, release_command) = action_context.block_next_command();
    start_command(&router, printf_safe_request()).await;
    command_started.await.unwrap();

    let command_runs = action_context.command_runs.clone();
    let restart = tokio::spawn(async move { command_runs.close_for_handover().await });
    tokio::task::yield_now().await;
    let restarted_while_running = restart.is_finished();
    let _ = release_command.send(());
    tokio::time::timeout(Duration::from_secs(5), restart)
        .await
        .unwrap()
        .unwrap();
    let delivered_before_restart = message_calls(&action_context);

    let refused = router
        .clone()
        .oneshot(post(
            "/sessions/sample-session/commands/execute",
            printf_safe_request(),
        ))
        .await
        .unwrap();
    let refused = response_parts(refused).await;
    // The server keeps serving when exec fails.
    action_context.command_runs.reopen();
    let uri = start_command(&router, printf_safe_request()).await;
    let retried = response_parts(get_run(&router, &uri).await).await;

    assert_eq!(
        (
            restarted_while_running,
            delivered_before_restart,
            refused,
            retried,
        ),
        (
            false,
            1,
            (
                StatusCode::SERVICE_UNAVAILABLE,
                json!({"error": "watch-web is restarting to update; run the command again"}),
            ),
            (
                StatusCode::OK,
                json!({"status": "finished", "exitCode": 0, "succeeded": true, "timedOut": false}),
            ),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn result_of_a_run_is_answered_after_a_restart(mut action_context: ActionContext) {
    save_command_session(&action_context, "Run `! printf safe` now.");
    let router = action_context.router();
    let uri = start_command(&router, printf_safe_request()).await;
    // A restart starts from here.
    action_context.command_runs.close_for_handover().await;
    let handed_over = action_context.temp_dir.path().join("command-runs.json");
    action_context.command_runs.save_finished(&handed_over);

    action_context.command_runs = Default::default();
    action_context.command_runs.restore_finished(&handed_over);
    let response = response_parts(get_run(&action_context.router(), &uri).await).await;

    assert_eq!(
        response,
        (
            StatusCode::OK,
            json!({"status": "finished", "exitCode": 0, "succeeded": true, "timedOut": false}),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn restart_does_not_wait_without_a_running_command(action_context: ActionContext) {
    let closed = tokio::time::timeout(
        Duration::from_secs(1),
        action_context.command_runs.close_for_handover(),
    )
    .await;
    // Nothing to hand over, so a missing state directory does not stop the restart.
    let saved = action_context.command_runs.save_running(None).is_ok();

    assert_eq!((closed, saved), (Ok(()), true));
}

#[rstest]
#[tokio::test]
async fn run_fails_when_the_session_ends_while_the_command_runs(action_context: ActionContext) {
    let mut session = save_command_session(&action_context, "Run `! printf safe` now.");
    let router = action_context.router();
    let (command_started, release_command) = action_context.block_next_command();
    let uri = start_command(&router, printf_safe_request()).await;
    command_started.await.unwrap();

    session.status = SessionStatus::Ended;
    action_context.save_session(&session);
    let _ = release_command.send(());
    let response = response_parts(get_run(&router, &uri).await).await;

    assert_eq!(
        (response, message_calls(&action_context)),
        (
            (
                StatusCode::OK,
                json!({"status": "failed", "error": "session has ended"}),
            ),
            0,
        ),
    );
}

async fn cancel_run(router: &Router, run_uri: &str) -> (StatusCode, Value) {
    let request = post(&format!("{run_uri}/cancel"), json!({}));
    response_parts(router.clone().oneshot(request).await.unwrap()).await
}

fn sent_messages(context: &ActionContext) -> Vec<Value> {
    let calls = context.runtime.calls.lock().unwrap();
    calls
        .iter()
        .filter(|call| call["kind"] == "message")
        .map(|call| {
            let content = call["content"].as_str().unwrap();
            // The queued prompt id differs on every run.
            let (_, marker) = content
                .split_once("<!-- armyknife-queued-prompt-id:")
                .unwrap();
            let (message_id, _) = marker.split_once(" -->").unwrap();
            json!(content.replace(message_id, "<message-id>"))
        })
        .collect()
}

#[rstest]
#[tokio::test]
async fn cancelled_command_is_listed_as_cancelling_and_reports_its_output(
    action_context: ActionContext,
) {
    let mut session = save_command_session(&action_context, "Run `! printf safe` now.");
    session.label = Some("Sample session".to_string());
    action_context.save_session(&session);
    let router = action_context.router();
    let (command_started, release_command) = action_context.block_next_command();
    let uri = start_command(&router, printf_safe_request()).await;
    command_started.await.unwrap();

    let first = cancel_run(&router, &uri).await;
    let second = cancel_run(&router, &uri).await;
    let while_stopping = running_commands(&action_context);
    let _ = release_command.send(());
    let status = response_parts(get_run(&router, &uri).await).await;
    let after_end = cancel_run(&router, &uri).await;
    let status_after_end = response_parts(get_run(&router, &uri).await).await;
    let expected_message = indoc! {r#"
        Command cancelled in {cwd}.

        Command:
        ```
        $ printf safe
        ```

        Output:
        ```
        fixture output
        ```
    "#}
    .replace(
        "{cwd}",
        &action_context.temp_dir.path().display().to_string(),
    );

    let accepted = (StatusCode::OK, json!({}));
    let cancelled = (StatusCode::OK, json!({"status": "cancelled"}));
    assert_eq!(
        (
            first,
            second,
            while_stopping,
            status,
            after_end,
            status_after_end,
            sent_messages(&action_context),
        ),
        (
            accepted.clone(),
            accepted.clone(),
            json!([{
                "runId": "[run id]",
                "sessionId": "sample-session",
                "sessionTitle": "Sample session",
                "messageText": "Run `! printf safe` now.",
                "commands": ["printf safe"],
                "startedAt": true,
                "cancelling": true,
            }]),
            cancelled.clone(),
            accepted,
            cancelled,
            vec![json!(
                crate::commands::agent::watch_web::messages::queued_prompt::add_id_marker(
                    expected_message.trim_end(),
                    "<message-id>",
                )
            )],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn cancelling_a_finished_run_keeps_its_result(action_context: ActionContext) {
    save_command_session(&action_context, "Run `! printf safe` now.");
    let router = action_context.router();
    let uri = start_command(&router, printf_safe_request()).await;
    get_run(&router, &uri).await;

    let response = cancel_run(&router, &uri).await;
    let status = response_parts(get_run(&router, &uri).await).await;

    assert_eq!(
        (response, status),
        (
            (StatusCode::OK, json!({})),
            (
                StatusCode::OK,
                json!({"status": "finished", "exitCode": 0, "succeeded": true, "timedOut": false}),
            ),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn command_of_an_ended_session_can_be_cancelled(action_context: ActionContext) {
    let mut session = save_command_session(&action_context, "Run `! printf safe` now.");
    let router = action_context.router();
    let (command_started, release_command) = action_context.block_next_command();
    let uri = start_command(&router, printf_safe_request()).await;
    command_started.await.unwrap();

    session.status = SessionStatus::Ended;
    action_context.save_session(&session);
    let response = cancel_run(&router, &uri).await;
    let _ = release_command.send(());
    let status = response_parts(get_run(&router, &uri).await).await;

    assert_eq!(
        (response, status, message_calls(&action_context)),
        (
            (StatusCode::OK, json!({})),
            (
                StatusCode::OK,
                json!({"status": "cancelled", "undelivered": true}),
            ),
            0,
        ),
    );
}

#[rstest]
#[case::unknown_run("sample-session", Some("unknown-run"))]
#[case::run_of_another_session("other-session", None)]
#[tokio::test]
async fn cancelling_an_untracked_run_is_not_found(
    #[case] session_id: &str,
    #[case] run_id: Option<&str>,
    action_context: ActionContext,
) {
    save_command_session(&action_context, "Run `! printf safe` now.");
    let router = action_context.router();
    let uri = start_command(&router, printf_safe_request()).await;
    let started_run_id = uri.rsplit('/').next().unwrap();
    let run_id = run_id.unwrap_or(started_run_id);

    let response = cancel_run(
        &router,
        &format!("/sessions/{session_id}/commands/runs/{run_id}"),
    )
    .await;

    assert_eq!(
        response,
        (
            StatusCode::NOT_FOUND,
            json!({
                "error": "the result of this command is no longer tracked; check the conversation",
            }),
        ),
    );
}

#[rstest]
#[case::unknown_run("sample-session", Some("unknown-run"))]
#[case::run_of_another_session("other-session", None)]
#[tokio::test]
async fn untracked_runs_are_not_found(
    #[case] session_id: &str,
    #[case] run_id: Option<&str>,
    action_context: ActionContext,
) {
    save_command_session(&action_context, "Run `! printf safe` now.");
    let router = action_context.router();
    let uri = start_command(&router, printf_safe_request()).await;
    let started_run_id = uri.rsplit('/').next().unwrap();
    let run_id = run_id.unwrap_or(started_run_id);

    let response = get_run(
        &router,
        &format!("/sessions/{session_id}/commands/runs/{run_id}"),
    )
    .await;

    assert_eq!(
        response_parts(response).await,
        (
            StatusCode::NOT_FOUND,
            json!({
                "error": "the result of this command is no longer tracked; check the conversation",
            }),
        ),
    );
}
