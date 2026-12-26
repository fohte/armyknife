use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use anyhow::anyhow;
use serde_json::Value;
use tungstenite::WebSocket;

use super::super::RequestError;
use super::thread_resume_request;

pub(super) const THREAD_RESUME_RETRY_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Clone, Copy)]
pub(super) struct ResumeRetryTiming {
    pub(super) timeout: Duration,
    pub(super) interval: Duration,
}

pub(super) fn is_unloaded_thread_rejection(error: &RequestError, thread_id: &str) -> bool {
    let expected_message = format!("thread not found: {thread_id}");
    matches!(
        error,
        RequestError::Rejected(rejection)
            if rejection.code == Some(-32600)
                && rejection.message.as_deref() == Some(expected_message.as_str())
    )
}

/// Resumes a thread that is not loaded, unarchiving it first if Codex refuses for that reason.
pub(super) fn resume_unloaded_thread(
    socket: &mut WebSocket<UnixStream>,
    thread_id: &str,
    request_id: u64,
) -> std::result::Result<(), RequestError> {
    match resume_thread_once(socket, thread_id, request_id) {
        Err(error) if is_archived_thread_rejection(&error, thread_id) => {
            super::super::archive::unarchive_thread_on(socket, thread_id)?;
            resume_thread_once(socket, thread_id, request_id)
        }
        result => result,
    }
}

fn is_archived_thread_rejection(error: &RequestError, thread_id: &str) -> bool {
    let expected_prefix = format!("session {thread_id} is archived.");
    matches!(
        error,
        RequestError::Rejected(rejection)
            if rejection.method == "thread/resume"
                && rejection.code == Some(-32600)
                && rejection
                    .message
                    .as_deref()
                    .is_some_and(|message| message.starts_with(&expected_prefix))
    )
}

pub(super) fn resume_thread_with_retry(
    socket: &mut WebSocket<UnixStream>,
    thread_id: &str,
    timeout: Duration,
    retry_interval: Duration,
) -> std::result::Result<(Value, Vec<Value>), RequestError> {
    let started_at = Instant::now();
    let Some(deadline) = started_at.checked_add(timeout) else {
        return Err(RequestError::Transport(anyhow!(
            "Codex app-server thread/resume deadline overflowed"
        )));
    };
    let request = thread_resume_request(thread_id);
    let mut rollout_rejection_count = 0;

    loop {
        match super::super::send_request_and_collect_notifications_until(socket, &request, deadline)
        {
            Ok((response, response_notifications)) => {
                if rollout_rejection_count > 0 {
                    log_retry_summary(thread_id, rollout_rejection_count, started_at, "resumed");
                }
                return Ok((response, response_notifications));
            }
            Err(error) => {
                if !is_retryable_rollout_rejection(&error, thread_id) {
                    if rollout_rejection_count > 0 {
                        log_retry_summary(
                            thread_id,
                            rollout_rejection_count,
                            started_at,
                            "stopped",
                        );
                    }
                    return Err(error);
                }

                rollout_rejection_count += 1;
                let time_left = deadline.saturating_duration_since(Instant::now());
                if time_left <= retry_interval {
                    log_retry_summary(thread_id, rollout_rejection_count, started_at, "deadline");
                    return Err(error);
                }
                // A retryable resume rejection triggers this backoff; no state is polled during the delay.
                // ast-grep-ignore: no-polling-timer
                std::thread::sleep(retry_interval);
            }
        }
    }
}

fn is_retryable_rollout_rejection(error: &RequestError, thread_id: &str) -> bool {
    is_rollout_not_found_rejection(error, thread_id) || is_empty_rollout_rejection(error, thread_id)
}

fn is_rollout_not_found_rejection(error: &RequestError, thread_id: &str) -> bool {
    let expected_message = format!("no rollout found for thread id {thread_id}");
    matches!(
        error,
        RequestError::Rejected(rejection)
            if rejection.method == "thread/resume"
                && rejection.code == Some(-32600)
                && rejection.message.as_deref() == Some(expected_message.as_str())
    )
}

pub(in crate::commands::agent::codex_steer) fn resume_thread_once(
    socket: &mut WebSocket<UnixStream>,
    thread_id: &str,
    request_id: u64,
) -> std::result::Result<(), RequestError> {
    super::super::send_request_response(
        socket,
        &super::thread_resume_request_with_id(thread_id, request_id),
    )
    .map(|_| ())
}

pub(in crate::commands::agent::codex_steer) fn confirms_missing_rollout(
    error: &RequestError,
    thread_id: &str,
) -> bool {
    is_rollout_not_found_rejection(error, thread_id)
}

fn is_empty_rollout_rejection(error: &RequestError, thread_id: &str) -> bool {
    matches!(
        error,
        RequestError::Rejected(rejection)
            if rejection.code == Some(-32603)
                && rejection.message.as_deref().is_some_and(|message| {
                    message.contains("failed to read session metadata ")
                        && message.ends_with(" is empty")
                        && message.contains(thread_id)
                })
    )
}

fn log_retry_summary(
    thread_id: &str,
    rollout_rejection_count: usize,
    started_at: Instant,
    outcome: &'static str,
) {
    tracing::debug!(
        event = "agent.codex_steer.thread_resume_retry_completed",
        session = %thread_id,
        rollout_rejections = rollout_rejection_count,
        elapsed_ms = started_at.elapsed().as_millis() as u64,
        outcome,
    );
}
