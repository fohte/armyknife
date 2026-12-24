use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use axum::Json;
use axum::extract::{Path as RoutePath, State};
use indoc::indoc;
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use super::{
    ActionState, ApiError, CommandResult, load_session, resolve_sessions_dir, run_blocking,
};
use crate::commands::agent::store;
use crate::commands::agent::types::{Engine, Session, SessionStatus};

mod candidates;
mod control;
mod output;
mod process;
mod runs;
mod stop;
mod transcript;

pub(in crate::commands::agent::watch_web) use control::CommandControl;
pub(super) use output::output_events;
pub(super) use process::execute_command;
#[cfg(test)]
pub(super) use process::run_command;
use runs::{ActiveRun, AdoptedRun, Cancel, HandedOverRun, NewRun, RunStatus};
pub(in crate::commands::agent::watch_web) use runs::{
    CommandRuns, RunningCommand, finished_runs_path, running_runs_path,
};
use transcript::transcript_contains_message;

const COMMAND_TIMEOUT: Duration = Duration::from_secs(10 * 60);
// Short enough for proxies and mobile networks to keep the request open.
const RUN_STATUS_WAIT: Duration = Duration::from_secs(20);
// How much of the output of a command is kept.
const OUTPUT_TAIL_BYTES: usize = 16 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ExecuteRequest {
    message_text: String,
    commands: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ExecuteResponse {
    run_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PreviewResponse {
    cwd: String,
}

pub(super) async fn preview(
    State(state): State<ActionState>,
    RoutePath(id): RoutePath<String>,
    Json(request): Json<ExecuteRequest>,
) -> Result<Json<PreviewResponse>, ApiError> {
    let session = load_session(state.clone(), id).await?;
    if session.status == SessionStatus::Ended {
        return Err(ApiError::conflict("session has ended"));
    }
    validate_request(&request)?;
    validate_message_source(state.clone(), &session, &request).await?;
    Ok(Json(PreviewResponse {
        cwd: display_cwd(&session.cwd, crate::shared::dirs::home_dir().as_deref()),
    }))
}

fn display_cwd(cwd: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| cwd.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~/{}", rest.display()),
        None => cwd.display().to_string(),
    }
}

pub(super) async fn execute(
    State(state): State<ActionState>,
    RoutePath(id): RoutePath<String>,
    Json(request): Json<ExecuteRequest>,
) -> Result<Json<ExecuteResponse>, ApiError> {
    let session = load_session(state.clone(), id).await?;
    if session.status == SessionStatus::Ended {
        return Err(ApiError::conflict("session has ended"));
    }
    validate_request(&request)?;

    let lock_key = (
        session.session_id.clone(),
        request.message_text.clone(),
        request.commands.clone(),
    );
    let lock = state
        .command_runs
        .try_lock(lock_key)
        .await
        .ok_or_else(|| ApiError::conflict("this command is already running"))?;

    validate_message_source(state.clone(), &session, &request).await?;

    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    let marker = user_marker(&session, &sessions_dir).await?;

    let titled_session = session.clone();
    let session_title = run_blocking(move || {
        Ok(super::super::sessions::cached_session_display_name(
            &titled_session,
        ))
    })
    .await?;
    let new_run = NewRun {
        session_id: session.session_id.clone(),
        session_title,
        message_text: request.message_text,
        commands: request.commands.clone(),
        cwd: session.cwd.clone(),
    };
    let (run_id, run) = state.command_runs.begin(new_run, lock).ok_or_else(|| {
        ApiError::unavailable("watch-web is restarting to update; run the command again")
    })?;
    // Detached from the request so that the result reaches the session even if the client leaves.
    let control = run.control();
    tokio::spawn(async move {
        let session_id = session.session_id.clone();
        let commands = request.commands;
        let outcome =
            run_and_deliver(state, session, sessions_dir, marker, commands, control).await;
        finish(run, &session_id, outcome);
    });

    Ok(Json(ExecuteResponse { run_id }))
}

async fn run_and_deliver(
    state: ActionState,
    session: Session,
    sessions_dir: PathBuf,
    marker: Option<String>,
    commands: Vec<String>,
    control: Arc<CommandControl>,
) -> Result<RunStatus, ApiError> {
    let script = command_script(&commands);
    let cwd = session.cwd.clone();
    let runtime = state.runtime.clone();
    let command_control = Arc::clone(&control);
    let result = wait_for_command(move || {
        runtime.execute_command(&cwd, &script, COMMAND_TIMEOUT, &command_control)
    })
    .await?;
    let cancelled = control.end();
    let result_message = command_result_message(&commands, &session.cwd, &result, cancelled);
    deliver(
        state,
        session.session_id,
        sessions_dir,
        marker,
        result,
        result_message,
        cancelled,
    )
    .await
}

/// Goes on with the commands that the replaced process left running.
pub(super) fn resume_adopted(state: &ActionState) {
    for AdoptedRun { run, handed } in state.command_runs.take_adopted() {
        let state = state.clone();
        let control = run.control();
        tokio::spawn(async move {
            let session_id = handed.listed.session_id.clone();
            let outcome = wait_for_adopted(state, handed, control).await;
            finish(run, &session_id, outcome);
        });
    }
}

async fn wait_for_adopted(
    state: ActionState,
    handed: HandedOverRun,
    control: Arc<CommandControl>,
) -> Result<RunStatus, ApiError> {
    let elapsed = chrono::Utc::now().timestamp_millis() - handed.listed.started_at;
    let remaining = COMMAND_TIMEOUT.saturating_sub(Duration::from_millis(
        u64::try_from(elapsed).unwrap_or_default(),
    ));
    let shell = handed.shell;
    let command_control = Arc::clone(&control);
    // Before anything that can fail, so that the shell is always reaped.
    let result = wait_for_command(move || {
        process::wait_for_adopted_shell(shell, remaining, &command_control)
    })
    .await?;
    let cancelled = control.end();
    let result_message =
        command_result_message(&handed.listed.commands, &handed.cwd, &result, cancelled);

    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    let session = load_session(state.clone(), handed.listed.session_id.clone()).await?;
    let marker = user_marker(&session, &sessions_dir).await?;
    deliver(
        state,
        handed.listed.session_id,
        sessions_dir,
        marker,
        result,
        result_message,
        cancelled,
    )
    .await
}

async fn wait_for_command(
    command: impl FnOnce() -> Result<CommandResult> + Send + 'static,
) -> Result<CommandResult, ApiError> {
    let (sender, receiver) = oneshot::channel();
    // Not `spawn_blocking`: a stop signal must not wait for the command.
    std::thread::spawn(move || {
        let _ = sender.send(command());
    });
    Ok(receiver.await.map_err(ApiError::internal)??)
}

fn finish(run: ActiveRun, session_id: &str, outcome: Result<RunStatus, ApiError>) {
    run.finish(outcome.unwrap_or_else(|error| {
        // No client may ever ask for this run, so the log is the only trace.
        tracing::warn!(
            session_id = %session_id,
            error = %error.message,
            "failed to run a command or deliver its result"
        );
        RunStatus::Failed {
            error: error.message,
        }
    }));
}

/// The marker that Claude needs to tell that a message came from watch-web.
async fn user_marker(session: &Session, sessions_dir: &Path) -> Result<Option<String>, ApiError> {
    if session.engine != Engine::Claude {
        return Ok(None);
    }
    let sessions_dir = sessions_dir.to_path_buf();
    let session_id = session.session_id.clone();
    run_blocking(move || store::ensure_watch_web_user_marker_from(&sessions_dir, &session_id))
        .await
        .map(Some)
}

async fn deliver(
    state: ActionState,
    session_id: String,
    sessions_dir: PathBuf,
    marker: Option<String>,
    result: CommandResult,
    result_message: String,
    cancelled: bool,
) -> Result<RunStatus, ApiError> {
    // The session can end or be resumed while the command runs.
    let session = load_session(state.clone(), session_id).await?;
    if session.status == SessionStatus::Ended {
        // Cancelling is how a command of an ended session is stopped, so it is not a failure.
        if cancelled {
            return Ok(RunStatus::Cancelled);
        }
        return Err(ApiError::conflict("session has ended"));
    }
    super::messages::send_queued_prompt_best_effort(super::messages::QueuedPromptDelivery {
        runtime: state.runtime,
        sessions_dir,
        session,
        marker,
        message_id: None,
        action_event_kind: None,
        action_event_data: None,
        queued_content: result_message.clone(),
        message_content: result_message,
        queued_attachments: Vec::new(),
        attachment_paths: Vec::new(),
        cleanup_attachments_on_failure: true,
    })
    .await?;

    if cancelled {
        return Ok(RunStatus::Cancelled);
    }
    Ok(RunStatus::Finished {
        exit_code: result.exit_code,
        succeeded: result.exit_code == 0 && !result.timed_out,
        timed_out: result.timed_out,
    })
}

/// Long-polls a run: responds when it finishes, or with its current status after
/// [`RUN_STATUS_WAIT`] or once the server starts shutting down for a restart.
pub(super) async fn run_status(
    State(state): State<ActionState>,
    RoutePath((id, run_id)): RoutePath<(String, String)>,
) -> Result<Json<RunStatus>, ApiError> {
    let mut status = state
        .command_runs
        .status(&id, &run_id)
        .ok_or_else(untracked_run)?;
    let shutdown = state.restart_shutdown;
    let finished_or_shutting_down = async {
        let finished = async {
            let _ = status
                .wait_for(|status| !matches!(status, RunStatus::Running))
                .await;
        };
        let shutting_down = async {
            match shutdown {
                Some(mut shutdown) => {
                    let _ = shutdown.wait_for(|shutdown| *shutdown).await;
                }
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = finished => {}
            () = shutting_down => {}
        }
    };
    // Running out of time is not an error: the client asks again.
    let _ = tokio::time::timeout(RUN_STATUS_WAIT, finished_or_shutting_down).await;
    let current = status.borrow().clone();
    Ok(Json(current))
}

/// Starts stopping a run and responds without waiting for it. Cancelling a run that has
/// ended or is already being cancelled succeeds and changes nothing.
pub(super) async fn cancel(
    State(state): State<ActionState>,
    RoutePath((id, run_id)): RoutePath<(String, String)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    match state.command_runs.cancel(&id, &run_id) {
        Cancel::Accepted => Ok(Json(serde_json::json!({}))),
        Cancel::Untracked => Err(untracked_run()),
        Cancel::Restarting => Err(ApiError::unavailable(
            "watch-web is restarting to update; cancel the command again",
        )),
    }
}

fn untracked_run() -> ApiError {
    ApiError::not_found_with(
        "the result of this command is no longer tracked; check the conversation",
    )
}

fn validate_request(request: &ExecuteRequest) -> Result<(), ApiError> {
    if request.message_text.trim().is_empty()
        || request.commands.is_empty()
        || request.commands.len() > 32
        || request
            .commands
            .iter()
            .any(|command| command.trim().is_empty())
    {
        return Err(ApiError::bad_request(
            "messageText and 1 to 32 non-empty commands are required",
        ));
    }
    Ok(())
}

fn command_script(commands: &[String]) -> String {
    let mut script = indoc! {"
        set +e
        __armyknife_bang_exit_code=0
    "}
    .to_string();
    for command in commands {
        script.push_str(command);
        script.push('\n');
        script.push_str(indoc! {"
            __armyknife_bang_command_exit_code=$?
            if [ \"$__armyknife_bang_command_exit_code\" -ne 0 ] && [ \"$__armyknife_bang_exit_code\" -eq 0 ]; then __armyknife_bang_exit_code=$__armyknife_bang_command_exit_code; fi
        "});
    }
    script.push_str("exit \"$__armyknife_bang_exit_code\"");
    script
}

async fn validate_message_source(
    state: ActionState,
    session: &Session,
    request: &ExecuteRequest,
) -> Result<(), ApiError> {
    let not_present =
        || ApiError::conflict("the selected command is not present in the session conversation");
    if !candidates::commands_are_candidates(&request.message_text, &request.commands) {
        return Err(not_present());
    }

    let expected_message = request.message_text.clone();
    if let Some(transcript_path) = session.transcript_path.clone()
        && run_blocking({
            let expected_message = expected_message.clone();
            move || transcript_contains_message(&transcript_path, &expected_message)
        })
        .await?
    {
        return Ok(());
    }

    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    let message_loaders = state.message_loaders.clone();
    let session_id = session.session_id.clone();
    let found = run_blocking(move || {
        super::super::messages::conversation_contains_markdown_source(
            &session_id,
            |id| store::load_session_from(&sessions_dir, id),
            |id| store::watch_web_user_marker_from(&sessions_dir, id),
            &message_loaders,
            &expected_message,
        )
    })
    .await?;
    if found { Ok(()) } else { Err(not_present()) }
}

fn command_result_message(
    commands: &[String],
    cwd: &Path,
    result: &CommandResult,
    cancelled: bool,
) -> String {
    let status = if cancelled {
        "cancelled".to_string()
    } else if result.timed_out {
        format!("timed out after {} minutes", COMMAND_TIMEOUT.as_secs() / 60)
    } else {
        format!("exited with code {}", result.exit_code)
    };
    let command_lines = commands
        .iter()
        .map(|command| format!("$ {command}"))
        .collect::<Vec<_>>()
        .join("\n");
    let output = if result.output.is_empty() {
        "(empty)"
    } else {
        &result.output
    };
    format!(
        indoc! {"
            Command {} in {}.

            Command:
            {}

            Output:
            {}
        "},
        status,
        cwd.display(),
        markdown_code_block(&command_lines),
        markdown_code_block(output),
    )
    .trim_end_matches('\n')
    .to_string()
}

fn markdown_code_block(content: &str) -> String {
    let longest_backtick_run = content
        .as_bytes()
        .split(|byte| *byte != b'`')
        .map(<[u8]>::len)
        .max()
        .unwrap_or_default();
    let fence = "`".repeat(3.max(longest_backtick_run + 1));
    let mut block = String::with_capacity(fence.len() * 2 + content.len() + 2);
    block.push_str(&fence);
    block.push('\n');
    block.push_str(content);
    block.push('\n');
    block.push_str(&fence);
    block
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use indoc::indoc;
    use rstest::rstest;

    use super::{command_script, display_cwd};

    #[rstest]
    #[case::home("/home/example", Some("/home/example"), "~")]
    #[case::inside_home("/home/example/src/app", Some("/home/example"), "~/src/app")]
    #[case::sibling_of_home("/home/example-2/src", Some("/home/example"), "/home/example-2/src")]
    #[case::unknown_home("/home/example/src", None, "/home/example/src")]
    fn display_cwd_shortens_the_home_directory(
        #[case] cwd: &str,
        #[case] home: Option<&str>,
        #[case] expected: &str,
    ) {
        assert_eq!(display_cwd(Path::new(cwd), home.map(Path::new)), expected);
    }

    #[test]
    fn command_script_runs_every_command_and_preserves_the_first_failure() {
        let script = command_script(&["printf first".to_string(), "printf second".to_string()]);

        assert_eq!(
            script,
            indoc! {"
                set +e
                __armyknife_bang_exit_code=0
                printf first
                __armyknife_bang_command_exit_code=$?
                if [ \"$__armyknife_bang_command_exit_code\" -ne 0 ] && [ \"$__armyknife_bang_exit_code\" -eq 0 ]; then __armyknife_bang_exit_code=$__armyknife_bang_command_exit_code; fi
                printf second
                __armyknife_bang_command_exit_code=$?
                if [ \"$__armyknife_bang_command_exit_code\" -ne 0 ] && [ \"$__armyknife_bang_exit_code\" -eq 0 ]; then __armyknife_bang_exit_code=$__armyknife_bang_command_exit_code; fi
                exit \"$__armyknife_bang_exit_code\"
            "}
            .trim_end(),
        );
    }
}
