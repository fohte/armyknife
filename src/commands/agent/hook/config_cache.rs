use std::cell::{OnceCell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::Result;

use super::{HookEvent, HookInput, ProcessResult, SideEffects};
use crate::commands::agent::store;
use crate::commands::agent::types::Session;
use crate::shared::config::{self, Config};
use crate::shared::env_var::EnvVars;

#[derive(Clone, Default)]
pub(super) struct HookConfigCache {
    inner: Rc<HookConfigCacheInner>,
}

#[derive(Default)]
struct HookConfigCacheInner {
    config: OnceCell<Config>,
    persistent_skill_session: RefCell<Option<PersistentSkillSessionHint>>,
}

#[derive(Clone, Debug)]
pub(super) struct PersistentSkillSessionHint {
    pub(super) cwd: PathBuf,
    pub(super) work_type: Option<String>,
    pub(super) has_persistent_skill_state: bool,
}

pub(super) fn new_hook_config_cache() -> HookConfigCache {
    HookConfigCache::default()
}

pub(super) fn cached_hook_config(cache: &HookConfigCache) -> &Config {
    cache
        .inner
        .config
        .get_or_init(config::load_config_or_default)
}

pub(super) fn remember_persistent_skill_session(cache: &HookConfigCache, session: &Session) {
    *cache.inner.persistent_skill_session.borrow_mut() = Some(PersistentSkillSessionHint {
        cwd: session.cwd.clone(),
        work_type: session.work_type.clone(),
        has_persistent_skill_state: session.persistent_skill.is_some(),
    });
}

pub(super) fn persistent_skill_session(
    cache: &HookConfigCache,
) -> Option<PersistentSkillSessionHint> {
    cache.inner.persistent_skill_session.borrow().clone()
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
    let stop_hook_instruction = agent_config
        .as_ref()
        .and_then(super::stop::configured_instruction);
    process_hook_event_impl_with_instruction_and_config_cache(
        event,
        input,
        sessions_dir,
        side_effects,
        stop_hook_instruction,
        config_cache,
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

    super::process_hook_event_impl_with_env_and_parent_notification_with_cached_config(
        event,
        input,
        sessions_dir,
        side_effects,
        stop_hook_instruction,
        env,
        config_cache.clone(),
        move |event, session, input, sessions_dir| {
            #[cfg(test)]
            let agent_config = crate::shared::config::AgentConfig::default();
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
                    &agent_config,
                    &mut send,
                );
                Ok(())
            } else {
                super::unreported_stop::notify_if_unreported(
                    session,
                    input,
                    sessions_dir,
                    &agent_config,
                    send,
                )
            }
        },
    )
}
