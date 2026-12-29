use std::path::Path;

use anyhow::Result;
use chrono::{DateTime, TimeDelta, Utc};

use super::config_cache::{HookConfigCache, cached_hook_config};
use super::{HookEvent, HookInput, ProcessResult, Session, SideEffects};
use crate::commands::agent::store;
use crate::shared::env_var::EnvVars;

pub(super) fn should_skip_time_only_tool_use_save(
    event: HookEvent,
    saved_session: Option<&Session>,
    updated_session: &Session,
    now: DateTime<Utc>,
) -> bool {
    if !matches!(event, HookEvent::PreToolUse | HookEvent::PostToolUse) {
        return false;
    }
    let Some(saved_session) = saved_session else {
        return false;
    };
    if now.signed_duration_since(saved_session.updated_at)
        >= TimeDelta::seconds(store::SORT_STABILITY_THRESHOLD_SECS)
    {
        return false;
    }

    let mut session_without_timestamp_change = updated_session.clone();
    session_without_timestamp_change.updated_at = saved_session.updated_at;
    session_without_timestamp_change == *saved_session
}

pub(super) fn process_hook_event_with_config_cache(
    event: HookEvent,
    input: HookInput,
    config_cache: HookConfigCache,
) -> Result<ProcessResult> {
    let sessions_dir = store::sessions_dir()?;
    process_hook_event_impl_with_config_cache(
        event,
        input,
        &sessions_dir,
        &SideEffects::all(),
        config_cache,
    )
}

pub(super) fn process_hook_event_impl_with_config_cache(
    event: HookEvent,
    input: HookInput,
    sessions_dir: &Path,
    side_effects: &SideEffects,
    config_cache: HookConfigCache,
) -> Result<ProcessResult> {
    let agent_config = (event == HookEvent::Stop).then(|| &cached_hook_config(&config_cache).agent);
    let stop_hook_instruction = agent_config.and_then(super::stop::configured_instruction);
    process_hook_event_impl_with_instruction_and_config_cache(
        event,
        input,
        sessions_dir,
        side_effects,
        stop_hook_instruction,
        config_cache.clone(),
    )
}

pub(super) fn process_hook_event_impl_with_instruction_and_config_cache(
    event: HookEvent,
    input: HookInput,
    sessions_dir: &Path,
    side_effects: &SideEffects,
    stop_hook_instruction: Option<&str>,
    config_cache: HookConfigCache,
) -> Result<ProcessResult> {
    process_hook_event_impl_with_env_and_config_cache(
        event,
        input,
        sessions_dir,
        side_effects,
        stop_hook_instruction,
        EnvVars::load(),
        config_cache,
    )
}

pub(super) fn process_hook_event_impl_with_env_and_config_cache(
    event: HookEvent,
    input: HookInput,
    sessions_dir: &Path,
    side_effects: &SideEffects,
    stop_hook_instruction: Option<&str>,
    env: EnvVars,
    config_cache: HookConfigCache,
) -> Result<ProcessResult> {
    #[cfg(not(test))]
    let session_id = input.session_id.clone();

    super::process_hook_event_impl_with_env_and_parent_notification_with_config_cache(
        super::HookEventProcessingContext {
            event,
            input,
            sessions_dir,
            side_effects,
            stop_hook_instruction,
            env,
            config_cache: config_cache.clone(),
        },
        move |event, session, input, sessions_dir| {
            #[cfg(test)]
            let agent_config = &crate::shared::config::AgentConfig::default();
            #[cfg(not(test))]
            let agent_config = &cached_hook_config(&config_cache).agent;
            let mut send = |recipient: &str, message: &str| {
                #[cfg(test)]
                let _ = (recipient, message);
                #[cfg(not(test))]
                super::parent_notification::spawn(&session_id, recipient, message);
            };
            if event == HookEvent::StopFailure {
                let error = super::failed_stop_notification::error_from_hook_input(input);
                super::failed_stop_notification::notify_if_failed(
                    session,
                    input.agent_id.as_deref(),
                    &error,
                    sessions_dir,
                    agent_config,
                    &mut send,
                );
                Ok(())
            } else {
                super::unreported_stop::notify_if_unreported(
                    session,
                    input,
                    sessions_dir,
                    agent_config,
                    send,
                )
            }
        },
    )
}
