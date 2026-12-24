//! Completing a to-do once the commands of its body have succeeded.

use axum::Router;
use axum::http::StatusCode;
use indoc::formatdoc;
use rstest::rstest;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::{
    cancel_run, get_run, message_calls, response_parts, running_commands, save_command_session,
    sent_messages, start_command,
};
use crate::commands::agent::store::{self, TodoResolution};
use crate::commands::agent::types::SessionStatus;
use crate::commands::agent::watch_web::actions::CommandResult;
use crate::commands::agent::watch_web::actions::tests::{ActionContext, action_context, post};
use crate::commands::agent::watch_web::messages::queued_prompt::add_id_marker;

const NOW_DONE: &str = "Run from todo-1, which is now done.";
const ALREADY_CLOSED: &str = "Run from todo-1, which was already closed.";
const STILL_OPEN: &str = "Run from todo-1, which is still open.";
const OTHERS_LEFT: &str =
    "Run from todo-1, which is still open: other commands in it have not succeeded yet.";

/// The message of a result without output.
fn result_message(context: &ActionContext, status: &str, todo: &str, command: &str) -> Value {
    let message = formatdoc! {"
        Command {status} in {cwd}.

        {todo}

        Command:
        ```
        $ {command}
        ```

        Output:
        ```
        (empty)
        ```",
        cwd = context.temp_dir.path().display(),
    };
    json!(add_id_marker(&message, "<message-id>"))
}

/// `check` stands for a command that the to-do does not require.
const BODY: &str = "Run `! printf first` and `! printf second`, then `! printf check`.";

fn save_todo(context: &ActionContext) {
    save_command_session(context, BODY);
    store::add_agent_todo_in(
        &context.temp_dir.path().join("sessions"),
        "sample-session",
        "Run the commands",
        Some(BODY),
        false,
    )
    .unwrap();
}

fn todo_request(body: &str, command: &str, required: &[&str]) -> Value {
    let required = required.iter().map(|command| [command]).collect::<Vec<_>>();
    json!({
        "messageText": body,
        "commands": [command],
        "todo": {"seq": 1, "requiredCommands": required},
    })
}

fn both(body: &str, command: &str) -> Value {
    todo_request(body, command, &["printf first", "printf second"])
}

async fn run(router: &Router, body: Value) {
    let uri = start_command(router, body).await;
    get_run(router, &uri).await;
}

fn resolution(context: &ActionContext) -> Option<TodoResolution> {
    store::agent_todos_from(&context.temp_dir.path().join("sessions"), "sample-session").unwrap()[0]
        .resolution
}

fn exit_with(context: &ActionContext, exit_code: i32) {
    context.set_command_result(CommandResult {
        exit_code,
        output: String::new(),
        timed_out: false,
    });
}

const DONE: Option<TodoResolution> = Some(TodoResolution::Completed);

#[rstest]
#[case::only_required_command_succeeds(&["printf first"], &[("printf first", 0, DONE)])]
#[case::fails_then_succeeds(
    &["printf first"],
    &[("printf first", 1, None), ("printf first", 0, DONE)],
)]
#[case::all_required_commands_succeed_in_any_order(
    &["printf first", "printf second"],
    &[("printf second", 0, None), ("printf first", 0, DONE)],
)]
#[case::one_required_command_repeated(
    &["printf first", "printf second"],
    &[("printf first", 0, None), ("printf first", 0, None)],
)]
#[case::command_that_is_not_required(&["printf first"], &[("printf check", 0, None)])]
#[tokio::test]
async fn todo_is_done_once_every_required_command_has_succeeded(
    #[case] required: &[&str],
    #[case] runs: &[(&str, i32, Option<TodoResolution>)],
    action_context: ActionContext,
) {
    save_todo(&action_context);
    let router = action_context.router();

    let mut after_each = Vec::new();
    for (command, exit_code, _) in runs {
        exit_with(&action_context, *exit_code);
        run(&router, todo_request(BODY, command, required)).await;
        after_each.push(resolution(&action_context));
    }

    let expected: Vec<_> = runs.iter().map(|(_, _, resolution)| *resolution).collect();
    assert_eq!(
        (after_each, message_calls(&action_context)),
        (expected, runs.len()),
    );
}

#[rstest]
#[case::the_last_required_command_succeeds(&["printf first"], "printf first", 0, NOW_DONE)]
#[case::a_required_command_fails(&["printf first"], "printf first", 1, STILL_OPEN)]
#[case::another_required_command_is_left(
    &["printf first", "printf second"],
    "printf first",
    0,
    OTHERS_LEFT,
)]
#[case::the_command_is_not_required(&["printf first"], "printf check", 0, OTHERS_LEFT)]
#[case::required_commands_are_unknown(&[], "printf first", 0, STILL_OPEN)]
#[tokio::test]
async fn result_names_the_todo_and_what_the_run_left_of_it(
    #[case] required: &[&str],
    #[case] command: &str,
    #[case] exit_code: i32,
    #[case] todo: &str,
    action_context: ActionContext,
) {
    save_todo(&action_context);
    exit_with(&action_context, exit_code);

    run(
        &action_context.router(),
        todo_request(BODY, command, required),
    )
    .await;

    let status = format!("exited with code {exit_code}");
    assert_eq!(
        sent_messages(&action_context),
        vec![result_message(&action_context, &status, todo, command)],
    );
}

#[rstest]
#[tokio::test]
async fn todo_is_done_when_the_first_started_command_ends_last(action_context: ActionContext) {
    save_todo(&action_context);
    let router = action_context.router();
    let (command_started, release_command) = action_context.block_next_command();
    let first = start_command(&router, both(BODY, "printf first")).await;
    command_started.await.unwrap();
    // Another page retries with what this list holds.
    let listed_todo = running_commands(&action_context)[0]["todo"].clone();

    run(&router, both(BODY, "printf second")).await;
    let while_first_runs = resolution(&action_context);
    let _ = release_command.send(());
    get_run(&router, &first).await;

    assert_eq!(
        (listed_todo, while_first_runs, resolution(&action_context)),
        (
            json!({"seq": 1, "requiredCommands": [["printf first"], ["printf second"]]}),
            None,
            DONE,
        ),
    );
}

#[rstest]
#[tokio::test]
async fn cancelled_command_leaves_the_todo_open_until_it_succeeds(action_context: ActionContext) {
    save_todo(&action_context);
    let router = action_context.router();
    let request = todo_request(BODY, "printf first", &["printf first"]);
    exit_with(&action_context, 0);
    let (command_started, release_command) = action_context.block_next_command();
    let uri = start_command(&router, request.clone()).await;
    command_started.await.unwrap();

    cancel_run(&router, &uri).await;
    // The command still exits with 0.
    let _ = release_command.send(());
    let status = response_parts(get_run(&router, &uri).await).await;
    let after_cancel = resolution(&action_context);
    run(&router, request).await;

    assert_eq!(
        (
            status,
            after_cancel,
            resolution(&action_context),
            sent_messages(&action_context),
        ),
        (
            (StatusCode::OK, json!({"status": "cancelled"})),
            None,
            DONE,
            vec![
                result_message(&action_context, "cancelled", STILL_OPEN, "printf first"),
                result_message(
                    &action_context,
                    "exited with code 0",
                    NOW_DONE,
                    "printf first",
                ),
            ],
        ),
    );
}

#[rstest]
#[case::completed_by_the_same_command(true, BODY, 1, &["printf first"])]
#[case::completed_and_required_commands_unknown(true, BODY, 1, &[])]
#[case::body_differs(false, "Run `! printf first`.", 1, &["printf first"])]
#[case::unknown_todo(false, BODY, 2, &["printf first"])]
#[tokio::test]
async fn command_of_a_closed_or_changed_todo_is_not_run(
    #[case] run_before: bool,
    #[case] body: &str,
    #[case] seq: i64,
    #[case] required: &[&str],
    action_context: ActionContext,
) {
    save_todo(&action_context);
    let router = action_context.router();
    if run_before {
        run(
            &router,
            todo_request(BODY, "printf first", &["printf first"]),
        )
        .await;
    }
    let calls_before = action_context.runtime.calls.lock().unwrap().len();
    let mut request = todo_request(body, "printf first", required);
    request["todo"]["seq"] = json!(seq);

    let response = router
        .clone()
        .oneshot(post("/sessions/sample-session/commands/execute", request))
        .await
        .unwrap();
    let response = response_parts(response).await;

    let calls_after = action_context.runtime.calls.lock().unwrap().len();
    assert_eq!(
        (response, calls_after - calls_before),
        (
            (
                StatusCode::CONFLICT,
                json!({
                    "error": "the to-do is closed or its text has changed",
                }),
            ),
            0,
        ),
    );
}

#[rstest]
#[tokio::test]
async fn successes_are_counted_again_after_the_body_changes(action_context: ActionContext) {
    save_todo(&action_context);
    exit_with(&action_context, 0);
    let router = action_context.router();
    let (command_started, release_command) = action_context.block_next_command();
    let first = start_command(&router, both(BODY, "printf first")).await;
    command_started.await.unwrap();
    let changed = format!("{BODY} Changed.");
    store::edit_agent_todo_from(
        &action_context.temp_dir.path().join("sessions"),
        "sample-session",
        1,
        "Run the commands",
        Some(&changed),
        false,
    )
    .unwrap();
    save_command_session(&action_context, &changed);
    let _ = release_command.send(());
    get_run(&router, &first).await;

    run(&router, both(&changed, "printf second")).await;
    let after_second = resolution(&action_context);
    run(&router, both(&changed, "printf first")).await;

    let status = "exited with code 0";
    assert_eq!(
        (
            after_second,
            resolution(&action_context),
            sent_messages(&action_context),
        ),
        (
            None,
            DONE,
            vec![
                result_message(&action_context, status, STILL_OPEN, "printf first"),
                result_message(&action_context, status, OTHERS_LEFT, "printf second"),
                result_message(&action_context, status, NOW_DONE, "printf first"),
            ],
        ),
    );
}

#[rstest]
#[case::succeeds(0, false, "exited with code 0")]
#[case::fails(1, false, "exited with code 1")]
#[case::is_cancelled(0, true, "cancelled")]
#[tokio::test]
async fn todo_rejected_while_its_command_runs_stays_rejected(
    #[case] exit_code: i32,
    #[case] cancel: bool,
    #[case] status: &str,
    action_context: ActionContext,
) {
    save_todo(&action_context);
    exit_with(&action_context, exit_code);
    let router = action_context.router();
    let (command_started, release_command) = action_context.block_next_command();
    let uri = start_command(
        &router,
        todo_request(BODY, "printf first", &["printf first"]),
    )
    .await;
    command_started.await.unwrap();

    store::resolve_agent_todo_from(
        &action_context.temp_dir.path().join("sessions"),
        "sample-session",
        1,
        TodoResolution::Rejected,
        None,
    )
    .unwrap();
    if cancel {
        cancel_run(&router, &uri).await;
    }
    let _ = release_command.send(());
    get_run(&router, &uri).await;

    assert_eq!(
        (resolution(&action_context), sent_messages(&action_context)),
        (
            Some(TodoResolution::Rejected),
            vec![result_message(
                &action_context,
                status,
                ALREADY_CLOSED,
                "printf first",
            )],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn result_is_delivered_when_the_todo_cannot_be_saved(action_context: ActionContext) {
    save_todo(&action_context);
    rusqlite::Connection::open(
        action_context
            .temp_dir
            .path()
            .join("sessions")
            .join("sessions.db"),
    )
    .unwrap()
    .execute_batch(
        "CREATE TRIGGER fail_todo_update BEFORE UPDATE ON agent_todo
         BEGIN SELECT RAISE(FAIL, 'todo unavailable'); END;",
    )
    .unwrap();
    exit_with(&action_context, 0);

    run(
        &action_context.router(),
        todo_request(BODY, "printf first", &["printf first"]),
    )
    .await;

    assert_eq!(
        (resolution(&action_context), sent_messages(&action_context)),
        (
            None,
            vec![result_message(
                &action_context,
                "exited with code 0",
                STILL_OPEN,
                "printf first",
            )],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn todo_is_done_when_the_result_cannot_be_delivered(action_context: ActionContext) {
    save_todo(&action_context);
    let router = action_context.router();
    let (command_started, release_command) = action_context.block_next_command();
    let uri = start_command(
        &router,
        todo_request(BODY, "printf first", &["printf first"]),
    )
    .await;
    command_started.await.unwrap();

    let mut session = save_command_session(&action_context, BODY);
    session.status = SessionStatus::Ended;
    action_context.save_session(&session);
    let _ = release_command.send(());
    let response = response_parts(get_run(&router, &uri).await).await;

    assert_eq!(
        (
            response,
            resolution(&action_context),
            message_calls(&action_context),
        ),
        (
            (
                StatusCode::OK,
                json!({"status": "failed", "error": "session has ended"}),
            ),
            DONE,
            0,
        ),
    );
}

#[rstest]
#[tokio::test]
async fn success_before_a_restart_counts_after_it(mut action_context: ActionContext) {
    save_todo(&action_context);
    run(&action_context.router(), both(BODY, "printf first")).await;
    action_context.command_runs.close_for_handover().await;
    let handed_over = action_context.temp_dir.path().join("command-runs.json");
    action_context.command_runs.save_finished(&handed_over);
    action_context.command_runs = Default::default();
    action_context.command_runs.restore_finished(&handed_over);

    run(&action_context.router(), both(BODY, "printf second")).await;

    assert_eq!(resolution(&action_context), DONE);
}
