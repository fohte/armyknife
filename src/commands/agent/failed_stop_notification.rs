use std::path::Path;

use crate::commands::agent::types::{ChildLaunchPermission, HookInput, Session};
use crate::shared::config::AgentConfig;
use crate::shared::sanitize::strip_angle_brackets;

use super::{parent_notification, store};

pub(super) fn error_from_hook_input(input: &HookInput) -> String {
    let error_type = input
        .error
        .as_deref()
        .filter(|error| !error.trim().is_empty());
    let error_message = input
        .error_details
        .as_deref()
        .filter(|error| !error.trim().is_empty())
        .or_else(|| {
            input
                .last_assistant_message
                .as_deref()
                .filter(|error| !error.trim().is_empty())
        });

    match (error_type, error_message) {
        (Some(error_type), Some(error_message)) => format!("{error_type}: {error_message}"),
        (Some(error_type), None) => error_type.to_string(),
        (None, Some(error_message)) => error_message.to_string(),
        (None, None) => "Unknown error".to_string(),
    }
}

pub(super) fn notify_if_failed(
    session: &Session,
    agent_id: Option<&str>,
    error: &str,
    sessions_dir: &Path,
    agent_config: &AgentConfig,
    mut notify: impl FnMut(&str, &str),
) -> bool {
    if agent_id.is_some() {
        return false;
    }
    let Some(parent_session_id) = session.ancestor_session_ids.last() else {
        return false;
    };
    if session.child_launch != ChildLaunchPermission::Deny {
        return false;
    }
    let Some(template) = agent_config.failed_stop_notification.as_deref() else {
        tracing::info!(
            event = "agent.failed_stop_notification.skipped",
            session = %session.session_id,
            parent_session = %parent_session_id,
            reason = "template_unconfigured",
        );
        return false;
    };

    let message = template
        .replace("{session_id}", &strip_angle_brackets(&session.session_id))
        .replace("{error}", &strip_angle_brackets(error));
    // Prevent the delayed unreported-stop worker from notifying about the same failure.
    if let Err(error) = store::clear_deferred_stop(sessions_dir, &session.session_id) {
        tracing::warn!(
            session = %session.session_id,
            error = %format!("{error:#}"),
            "failed to clear deferred-stop record before sending failure notification",
        );
    }
    notify(parent_session_id, &message);
    true
}

pub(super) fn notify_codex_failed_session(
    session: &Session,
    sessions_dir: &Path,
    agent_config: &AgentConfig,
) -> bool {
    let error = session
        .last_message
        .as_deref()
        .filter(|error| !error.trim().is_empty())
        .unwrap_or("Codex turn failed");
    notify_if_failed(
        session,
        None,
        error,
        sessions_dir,
        agent_config,
        |recipient, message| {
            parent_notification::spawn(&session.session_id, recipient, message);
        },
    )
}
