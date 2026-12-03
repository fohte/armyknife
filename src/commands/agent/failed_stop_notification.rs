use crate::commands::agent::types::{ChildLaunchPermission, HookInput, Session};
use crate::shared::config::AgentConfig;
use crate::shared::sanitize::strip_angle_brackets;

use super::parent_notification;

pub(super) fn error_from_hook_input(input: &HookInput) -> &str {
    input
        .error_details
        .as_deref()
        .filter(|error| !error.trim().is_empty())
        .or_else(|| {
            input
                .last_assistant_message
                .as_deref()
                .filter(|error| !error.trim().is_empty())
        })
        .or_else(|| {
            input
                .error
                .as_deref()
                .filter(|error| !error.trim().is_empty())
        })
        .unwrap_or("Unknown error")
}

pub(super) fn notify_if_failed(
    session: &Session,
    error: &str,
    agent_config: &AgentConfig,
    mut notify: impl FnMut(&str, &str),
) {
    let Some(parent_session_id) = session.ancestor_session_ids.last() else {
        return;
    };
    if session.child_launch != ChildLaunchPermission::Deny {
        return;
    }
    let Some(template) = agent_config.failed_stop_notification.as_deref() else {
        tracing::info!(
            event = "agent.failed_stop_notification.skipped",
            session = %session.session_id,
            parent_session = %parent_session_id,
            reason = "template_unconfigured",
        );
        return;
    };

    let message = template
        .replace("{session_id}", &strip_angle_brackets(&session.session_id))
        .replace("{error}", &strip_angle_brackets(error));
    notify(parent_session_id, &message);
}

pub(super) fn notify_codex_failed_session(session: &Session) {
    let agent_config = crate::shared::config::load_config_or_default().agent;
    let error = session
        .last_message
        .as_deref()
        .filter(|error| !error.trim().is_empty())
        .unwrap_or("Codex turn failed");
    notify_if_failed(session, error, &agent_config, |recipient, message| {
        parent_notification::spawn(&session.session_id, recipient, message);
    });
}
