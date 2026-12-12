use std::cell::{OnceCell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use crate::commands::agent::types::Session;
use crate::shared::config::{self, Config};

#[derive(Clone, Default)]
pub(super) struct HookConfigCache {
    inner: Rc<HookConfigCacheInner>,
}

#[derive(Default)]
struct HookConfigCacheInner {
    config: OnceCell<Config>,
    persistent_skill_session: RefCell<Option<PersistentSkillSessionHint>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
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
