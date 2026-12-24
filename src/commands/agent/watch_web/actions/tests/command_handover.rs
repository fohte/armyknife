//! Running commands handed over to the process that replaces watch-web. A new `CommandRuns`
//! stands in for `exec`, and the commands are real `sh` processes.

use std::ffi::CString;
use std::fs::File;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::Router;
use axum::body::BodyDataStream;
use axum::http::StatusCode;
use futures_util::StreamExt;
use indoc::{formatdoc, indoc};
use rstest::rstest;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::{
    cancel_run, get_run, message_calls, response_parts, save_command_session, sent_messages,
    start_command,
};
use crate::commands::agent::store;
use crate::commands::agent::watch_web::actions::tests::{ActionContext, action_context, post};
use crate::commands::agent::watch_web::messages::queued_prompt::add_id_marker;
use crate::infra::process::{wait_for_process_exit, wait_for_process_exit_event};
use crate::shared::command;

/// A conversation message that offers `command` to run.
fn command_message(command: &str) -> String {
    formatdoc! {"
        ```sh
        ! {command}
        ```"}
}

fn command_request(command: &str) -> Value {
    json!({
        "messageText": command_message(command),
        "commands": [command],
    })
}

/// Starts `command` in a real shell, and returns a router and the URI of the run.
async fn start_in_shell(context: &ActionContext, command: &str) -> (Router, String) {
    *context.runtime.real_shell.lock().unwrap() = true;
    save_command_session(context, &command_message(command));
    let router = context.router();
    let uri = start_command(&router, command_request(command)).await;
    (router, uri)
}

fn make_fifo(context: &ActionContext, name: &str) -> PathBuf {
    let path = context.temp_dir.path().join(name);
    let c_path = CString::new(path.as_os_str().as_bytes()).unwrap();
    // SAFETY: `c_path` is a NUL-terminated string that outlives the call.
    assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
    path
}

/// Blocks until the command reads the FIFO. The command ends its read when this is dropped.
async fn open_gate(path: PathBuf) -> File {
    tokio::task::spawn_blocking(move || File::options().write(true).open(path).unwrap())
        .await
        .unwrap()
}

/// The first half of a restart. Returns what the old process writes.
async fn hand_over(context: &ActionContext) -> Value {
    tokio::time::timeout(
        Duration::from_secs(5),
        context.command_runs.close_for_handover(),
    )
    .await
    .unwrap();
    let path = context.temp_dir.path().join("running.json");
    context.command_runs.save_running(Some(&path)).unwrap();
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

/// The second half of a restart, up to serving.
async fn take_over(context: &mut ActionContext, handed: &Value) {
    let path = context.temp_dir.path().join("running.json");
    std::fs::write(&path, handed.to_string()).unwrap();
    context.command_runs = Default::default();
    context.command_runs.restore_running(&path).await;
}

fn listed_runs(context: &ActionContext) -> Value {
    serde_json::to_value(context.command_runs.subscribe().borrow().clone()).unwrap()
}

fn shell_pid(handed: &Value) -> u32 {
    u32::try_from(handed[0]["pid"].as_u64().unwrap()).unwrap()
}

fn output_file(handed: &Value) -> &Path {
    Path::new(handed[0]["outputPath"].as_str().unwrap())
}

fn result_message(context: &ActionContext, status: &str, command: &str, output: &str) -> Value {
    let message = formatdoc! {"
        Command {status} in {cwd}.

        Command:
        ```
        $ {command}
        ```

        Output:
        ```
        {output}
        ```",
        cwd = context.temp_dir.path().display(),
    };
    json!(add_id_marker(&message, "<message-id>"))
}

#[rstest]
#[case::succeeds(0, false, 1)]
#[case::fails(3, false, 1)]
#[case::ends_before_the_new_process_waits_for_it(3, true, 1)]
#[case::handed_over_twice(3, false, 2)]
#[tokio::test]
async fn handed_over_command_sends_its_whole_output(
    #[case] exit_code: i32,
    #[case] ends_before_serving: bool,
    #[case] restarts: usize,
    mut action_context: ActionContext,
) {
    let gate = make_fifo(&action_context, "gate");
    let command = format!("echo before; cat gate; echo after; exit {exit_code}");
    let (_, uri) = start_in_shell(&action_context, &command).await;
    let writer = open_gate(gate).await;
    let listed_before = listed_runs(&action_context);
    for _ in 1..restarts {
        let handed = hand_over(&action_context).await;
        take_over(&mut action_context, &handed).await;
        let _ = action_context.router();
    }

    let handed = hand_over(&action_context).await;
    take_over(&mut action_context, &handed).await;
    let listed_after = listed_runs(&action_context);
    let router = if ends_before_serving {
        drop(writer);
        let exited =
            wait_for_process_exit_event(shell_pid(&handed), None, Some(Duration::from_secs(5)));
        assert!(exited.unwrap());
        action_context.router()
    } else {
        let router = action_context.router();
        drop(writer);
        router
    };
    let status = response_parts(get_run(&router, &uri).await).await;

    assert_eq!(
        (
            listed_after,
            status,
            sent_messages(&action_context),
            output_file(&handed).exists(),
        ),
        (
            listed_before,
            (
                StatusCode::OK,
                json!({
                    "status": "finished",
                    "exitCode": exit_code,
                    "succeeded": exit_code == 0,
                    "timedOut": false,
                }),
            ),
            vec![result_message(
                &action_context,
                &format!("exited with code {exit_code}"),
                &command,
                indoc! {"
                    before
                    after
                "},
            )],
            false,
        ),
    );
}

/// The data of the next event of an output stream.
async fn next_output(events: &mut BodyDataStream) -> Value {
    let frame = tokio::time::timeout(Duration::from_secs(5), events.next())
        .await
        .expect("an event should arrive")
        .expect("the stream should stay open")
        .unwrap();
    let data = std::str::from_utf8(&frame)
        .unwrap()
        .strip_prefix("data: ")
        .expect("a data event");
    serde_json::from_str(data).unwrap()
}

#[rstest]
#[tokio::test]
async fn handed_over_command_streams_its_output_from_before_and_after(
    mut action_context: ActionContext,
) {
    let first_gate = make_fifo(&action_context, "first");
    let second_gate = make_fifo(&action_context, "second");
    let command = "echo before; cat first; echo after; cat second";
    let (_, uri) = start_in_shell(&action_context, command).await;
    let first = open_gate(first_gate).await;

    let handed = hand_over(&action_context).await;
    take_over(&mut action_context, &handed).await;
    let router = action_context.router();
    let mut events = get_run(&router, "/sessions/sample-session/commands/output/events")
        .await
        .into_body()
        .into_data_stream();
    let before = next_output(&mut events).await;
    drop(first);
    let after = next_output(&mut events).await;
    drop(open_gate(second_gate).await);
    get_run(&router, &uri).await;

    let run_id = uri.rsplit('/').next().unwrap();
    assert_eq!(
        (before, after),
        (
            json!({"runId": run_id, "output": "before\n"}),
            json!({"runId": run_id, "output": indoc! {"
                before
                after
            "}}),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn handed_over_command_completes_its_todo(mut action_context: ActionContext) {
    let gate = make_fifo(&action_context, "gate");
    let body = command_message("cat gate");
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    *action_context.runtime.real_shell.lock().unwrap() = true;
    save_command_session(&action_context, &body);
    store::add_agent_todo_in(
        &sessions_dir,
        "sample-session",
        "Open the gate",
        Some(&body),
        false,
    )
    .unwrap();
    let mut request = command_request("cat gate");
    request["todo"] = json!({"seq": 1, "requiredCommands": [["cat gate"]]});
    let uri = start_command(&action_context.router(), request).await;
    let writer = open_gate(gate).await;

    let handed = hand_over(&action_context).await;
    take_over(&mut action_context, &handed).await;
    let router = action_context.router();
    drop(writer);
    get_run(&router, &uri).await;

    let todos = store::agent_todos_from(&sessions_dir, "sample-session").unwrap();
    let message = formatdoc! {"
        Command exited with code 0 in {cwd}.

        Run from todo-1, which is now done.

        Command:
        ```
        $ cat gate
        ```

        Output:
        ```
        (empty)
        ```",
        cwd = action_context.temp_dir.path().display(),
    };
    assert_eq!(
        (todos[0].resolution, sent_messages(&action_context)),
        (
            Some(store::TodoResolution::Completed),
            vec![json!(add_id_marker(&message, "<message-id>"))],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn handed_over_command_cannot_be_run_again(mut action_context: ActionContext) {
    let gate = make_fifo(&action_context, "gate");
    let (_, uri) = start_in_shell(&action_context, "cat gate").await;
    let writer = open_gate(gate).await;

    let handed = hand_over(&action_context).await;
    take_over(&mut action_context, &handed).await;
    let router = action_context.router();
    let request = post(
        "/sessions/sample-session/commands/execute",
        command_request("cat gate"),
    );
    let second = response_parts(router.clone().oneshot(request).await.unwrap()).await;
    drop(writer);
    get_run(&router, &uri).await;

    assert_eq!(
        second,
        (
            StatusCode::CONFLICT,
            json!({"error": "this command is already running"}),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn handed_over_command_can_be_cancelled(mut action_context: ActionContext) {
    let ready = make_fifo(&action_context, "ready");
    // The child leaves the process group of the shell.
    let command =
        r#"perl -e 'setpgrp(0, 0); open F, ">", "ready"; print F $$; close F; sleep 30' & wait"#;
    let (_, uri) = start_in_shell(&action_context, command).await;
    let child_pid: u32 = tokio::task::spawn_blocking(|| std::fs::read_to_string(ready).unwrap())
        .await
        .unwrap()
        .parse()
        .unwrap();

    let handed = hand_over(&action_context).await;
    take_over(&mut action_context, &handed).await;
    let router = action_context.router();
    let accepted = cancel_run(&router, &uri).await;
    let status = response_parts(get_run(&router, &uri).await).await;

    assert_eq!(
        (
            accepted,
            status,
            wait_for_process_exit(child_pid, Duration::from_secs(5)),
        ),
        (
            (StatusCode::OK, json!({})),
            (StatusCode::OK, json!({"status": "cancelled"})),
            true,
        ),
    );
}

#[rstest]
#[case::still_running(false)]
#[case::ended_before_the_new_process_waits_for_it(true)]
#[tokio::test]
async fn handed_over_command_is_not_stopped_however_long_ago_it_started(
    #[case] ends_before_serving: bool,
    mut action_context: ActionContext,
) {
    let gate = make_fifo(&action_context, "gate");
    let command = "echo before; cat gate; echo after; exit 3";
    let (_, uri) = start_in_shell(&action_context, command).await;
    let mut writer = Some(open_gate(gate).await);

    let mut handed = hand_over(&action_context).await;
    let an_hour_ago = chrono::Utc::now().timestamp_millis() - 60 * 60 * 1000;
    handed[0]["startedAt"] = json!(an_hour_ago);
    take_over(&mut action_context, &handed).await;
    if ends_before_serving {
        writer = None;
        let exited =
            wait_for_process_exit_event(shell_pid(&handed), None, Some(Duration::from_secs(5)));
        assert!(exited.unwrap());
    }
    let router = action_context.router();
    // Long enough for the new process to stop the command if it limited it.
    tokio::time::sleep(Duration::from_millis(200)).await;
    drop(writer);
    let status = response_parts(get_run(&router, &uri).await).await;

    assert_eq!(
        (status, sent_messages(&action_context)),
        (
            (
                StatusCode::OK,
                json!({"status": "finished", "exitCode": 3, "succeeded": false, "timedOut": false}),
            ),
            vec![result_message(
                &action_context,
                "exited with code 3",
                command,
                indoc! {"
                    before
                    after
                "},
            )],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn handed_over_process_that_is_not_a_child_fails_the_run(mut action_context: ActionContext) {
    save_command_session(&action_context, "Run `! printf safe` now.");
    let mut reaped = command::new("sh").args(["-c", ":"]).spawn().unwrap();
    reaped.wait().unwrap();
    let output = action_context.temp_dir.path().join("output");
    std::fs::write(&output, "").unwrap();
    let handed = json!([{
        "runId": "run-1",
        "sessionId": "sample-session",
        "sessionTitle": "Sample session",
        "messageText": "Run `! printf safe` now.",
        "commands": ["printf safe"],
        "startedAt": chrono::Utc::now().timestamp_millis(),
        "cancelling": false,
        "cwd": action_context.temp_dir.path(),
        "pid": reaped.id(),
        "outputPath": output,
    }]);

    take_over(&mut action_context, &handed).await;
    let uri = "/sessions/sample-session/commands/runs/run-1";
    let status = response_parts(get_run(&action_context.router(), uri).await).await;

    assert_eq!(
        (status, message_calls(&action_context), output.exists()),
        (
            (
                StatusCode::OK,
                json!({"status": "failed", "error": "the command is no longer a child of watch-web"}),
            ),
            0,
            false,
        ),
    );
}

// `exec` can fail, and the list of running commands can be impossible to write. Either way the
// old process goes on.
#[rstest]
#[case::exec_fails(Some("running.json"), true)]
#[case::no_state_directory(None, false)]
#[case::list_cannot_be_written(Some("gate/running.json"), false)]
#[tokio::test]
async fn command_goes_on_when_watch_web_is_not_replaced(
    #[case] list: Option<&str>,
    #[case] saved: bool,
    action_context: ActionContext,
) {
    let gate = make_fifo(&action_context, "gate");
    let (router, uri) = start_in_shell(&action_context, "cat gate; exit 3").await;
    let writer = open_gate(gate).await;

    action_context.command_runs.close_for_handover().await;
    let refused = cancel_run(&router, &uri).await;
    let path = list.map(|list| action_context.temp_dir.path().join(list));
    let written = action_context.command_runs.save_running(path.as_deref());
    drop(writer);
    // Long enough for the shell to end if the old process were not holding it.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let while_closed = (
        listed_runs(&action_context).as_array().map(Vec::len),
        message_calls(&action_context),
    );
    action_context.command_runs.reopen();
    let status = response_parts(get_run(&router, &uri).await).await;

    assert_eq!(
        (
            refused,
            written.is_ok(),
            while_closed,
            status,
            message_calls(&action_context),
        ),
        (
            (
                StatusCode::SERVICE_UNAVAILABLE,
                json!({"error": "watch-web is restarting to update; cancel the command again"}),
            ),
            saved,
            (Some(1), 0),
            (
                StatusCode::OK,
                json!({"status": "finished", "exitCode": 3, "succeeded": false, "timedOut": false}),
            ),
            1,
        ),
    );
}
