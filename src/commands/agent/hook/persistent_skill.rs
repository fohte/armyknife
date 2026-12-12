mod render;
mod resolve;

use std::path::Path;

use anyhow::{Context, Result};
use chrono::Utc;

use super::super::types::{
    Engine, HookEvent, HookInput, PersistentSkillDelivery, PersistentSkillState,
};
use super::{prompt_skill, store};
#[cfg(test)]
use crate::shared::config;
use crate::shared::dirs;

const ADDITIONAL_CONTEXT_LIMIT: usize = 10_000;
const CONTEXT_SAFETY_MARGIN: usize = 500;
const CONTEXT_SEPARATOR_UTF16_LEN: usize = 2;

pub(crate) fn resolve_skill_for_status(
    cwd: &Path,
    skill_name: &str,
    config_dir: Option<&Path>,
    home_dir: Option<&Path>,
) -> Result<(std::path::PathBuf, String)> {
    let resolved = resolve::resolve_skill(cwd, skill_name, config_dir, home_dir)?;
    let version = render::version(&resolved.contents, &resolved.path);
    Ok((resolved.path, version))
}

pub(super) fn prepare_hook_context(
    event: HookEvent,
    input: &HookInput,
    base_context: &str,
    config_cache: &super::HookConfigCache,
) -> Result<Option<String>> {
    Ok(prepare_hook_context_best_effort(event, input, || {
        if !is_eligible(event, input) {
            return Ok(None);
        }

        let sessions_dir = store::sessions_dir()?;
        let config = super::cached_hook_config(config_cache);
        let mut persistent_work_type = |cwd: &Path, name: &str| {
            crate::commands::agent::work_types::resolve_for_session(config, cwd)
                .get(name)
                .map(|entry| entry.persistent)
        };
        let config_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
            .filter(|path| !path.is_empty())
            .map(std::path::PathBuf::from);
        let home_dir = dirs::home_dir();
        prepare_hook_context_in_with_resolver(
            &sessions_dir,
            event,
            input,
            base_context,
            &mut persistent_work_type,
            config_dir.as_deref(),
            home_dir.as_deref(),
        )
    }))
}

fn prepare_hook_context_best_effort(
    event: HookEvent,
    input: &HookInput,
    prepare: impl FnOnce() -> Result<Option<String>>,
) -> Option<String> {
    match prepare() {
        Ok(context) => context,
        Err(error) => {
            tracing::warn!(
                event = "agent.persistent_skill.prepare_failed",
                session = %input.session_id,
                hook_event = ?event,
                error = %format!("{error:#}"),
            );
            None
        }
    }
}

#[cfg(test)]
fn prepare_hook_context_in(
    sessions_dir: &Path,
    event: HookEvent,
    input: &HookInput,
    base_context: &str,
    mut persistent_work_type: impl FnMut(&str) -> Option<bool>,
    config_dir: Option<&Path>,
    home_dir: Option<&Path>,
) -> Result<Option<String>> {
    prepare_hook_context_in_with_resolver(
        sessions_dir,
        event,
        input,
        base_context,
        |_, name| persistent_work_type(name),
        config_dir,
        home_dir,
    )
}

fn prepare_hook_context_in_with_resolver(
    sessions_dir: &Path,
    event: HookEvent,
    input: &HookInput,
    base_context: &str,
    mut persistent_work_type: impl FnMut(&Path, &str) -> Option<bool>,
    config_dir: Option<&Path>,
    home_dir: Option<&Path>,
) -> Result<Option<String>> {
    if !is_eligible(event, input) {
        return Ok(None);
    }

    let lock = store::lock_session_for_update(sessions_dir, &input.session_id)?;
    let Some(mut session) = lock.load()? else {
        return Ok(None);
    };
    let old_state = session.persistent_skill.clone();
    let current_work_type = session.work_type.as_deref();
    if current_work_type.is_none() && old_state.is_none() {
        return Ok(None);
    }
    let persistent_config =
        current_work_type.and_then(|name| persistent_work_type(&session.cwd, name));

    let Some(true) = persistent_config else {
        let Some(old_state) = old_state else {
            return Ok(None);
        };
        let context_skill_ended = (old_state.version_in_context.is_some()
            || old_state.delivery.is_some())
            && old_state.context_skill_name.as_deref() != current_work_type
            && !(current_work_type == Some(old_state.skill_name.as_str())
                && persistent_config.is_some());
        session.persistent_skill = None;
        lock.save(&session)?;
        let notice = context_skill_ended
            .then(|| ended_notice(&old_state))
            .flatten();
        if notice.is_some() {
            trace_role_ended(&session.session_id, &old_state, "work_type_changed");
        }
        tracing::info!(
            event = "agent.persistent_skill.state_cleared",
            session = %session.session_id,
            skill = %old_state.skill_name,
            reason = if persistent_config == Some(false) {
                "persistent_disabled"
            } else {
                "work_type_not_persistent"
            },
        );
        return Ok(append_context(base_context, notice.as_deref()));
    };

    let skill_name = current_work_type.context("persistent work type has no name")?;
    let resolved = match resolve::resolve_skill(&session.cwd, skill_name, config_dir, home_dir) {
        Ok(resolved) => resolved,
        Err(error) => {
            let message = format!("{error:#}");
            let mut state = old_state.unwrap_or_else(|| empty_state(skill_name));
            if clears_context_on_session_start(event, input.source.as_deref()) {
                state.version_in_context = None;
                state.context_skill_name = None;
                state.delivery = None;
            }
            let error_is_unchanged = state.last_error.as_deref() == Some(message.as_str());
            if !error_is_unchanged {
                tracing::warn!(
                    event = "agent.persistent_skill.resolve_failed",
                    session = %session.session_id,
                    skill = skill_name,
                    error = %message,
                );
                state.last_error = Some(message);
            }
            if session.persistent_skill.as_ref() != Some(&state) {
                session.persistent_skill = Some(state);
                lock.save(&session)?;
            }
            return Ok(None);
        }
    };
    let version = render::version(&resolved.contents, &resolved.path);
    let role_changed = old_state
        .as_ref()
        .is_some_and(|state| state.skill_name != skill_name);
    let notice = if role_changed {
        old_state.as_ref().and_then(ended_notice)
    } else {
        None
    };
    if notice.is_some()
        && let Some(old_state) = old_state.as_ref()
    {
        trace_role_ended(&session.session_id, old_state, "work_type_changed");
    }
    let mut state = if role_changed {
        empty_state(skill_name)
    } else {
        old_state.unwrap_or_else(|| empty_state(skill_name))
    };
    state.skill_path = Some(resolved.path.clone());
    state.last_error = None;

    if is_native_invocation(event, input, skill_name) {
        state.version_in_context = Some(version.clone());
        state.context_skill_name = Some(skill_name.to_owned());
        state.injected_at = Some(Utc::now());
        state.delivery = None;
        session.persistent_skill = Some(state);
        lock.save(&session)?;
        tracing::info!(
            event = "agent.persistent_skill.native_invocation_recorded",
            session = %session.session_id,
            skill = skill_name,
            version = %version,
        );
        return Ok(append_context(base_context, notice.as_deref()));
    }

    let reason = injection_reason(event, input.source.as_deref(), &state, skill_name, &version);
    let Some(reason) = reason else {
        if session.persistent_skill.as_ref() != Some(&state) {
            session.persistent_skill = Some(state);
            lock.save(&session)?;
        }
        return Ok(None);
    };

    if matches!(event, HookEvent::SessionStart) && input.source.as_deref() != Some("resume") {
        state.version_in_context = None;
        state.context_skill_name = None;
        state.delivery = None;
    }

    let prefix_context = context_parts(base_context, notice.as_deref());
    let context_separator_budget = if prefix_context.is_empty() {
        0
    } else {
        CONTEXT_SEPARATOR_UTF16_LEN
    };
    let maximum_budget = ADDITIONAL_CONTEXT_LIMIT
        .saturating_sub(CONTEXT_SAFETY_MARGIN)
        .saturating_sub(utf16_len(&prefix_context))
        .saturating_sub(context_separator_budget);
    let existing_delivery = state
        .delivery
        .as_ref()
        .filter(|delivery| delivery.version == version && delivery.budget > 0);
    let budget = existing_delivery.map_or(maximum_budget, |delivery| {
        delivery.budget.min(maximum_budget)
    });
    let parts = match render::render_parts(
        skill_name,
        &version,
        &resolved.path,
        &session.session_id,
        &resolved.contents,
        budget,
    ) {
        Ok(parts) => parts,
        Err(error) => {
            let message = format!("{error:#}");
            tracing::warn!(
                event = "agent.persistent_skill.render_failed",
                session = %session.session_id,
                skill = skill_name,
                version = %version,
                error = %message,
            );
            state.last_error = Some(message);
            session.persistent_skill = Some(state);
            lock.save(&session)?;
            return Ok(None);
        }
    };

    let current_part = state
        .delivery
        .as_ref()
        .filter(|delivery| {
            delivery.version == version
                && delivery.budget == budget
                && delivery.parts == parts.len()
        })
        .map_or(0, |delivery| delivery.next_part)
        .min(parts.len().saturating_sub(1));
    let skill_context = &parts[current_part];
    let full_context = context_parts(&prefix_context, Some(skill_context));
    let size = utf16_len(&full_context);
    if size > ADDITIONAL_CONTEXT_LIMIT - CONTEXT_SAFETY_MARGIN {
        tracing::warn!(
            event = "agent.persistent_skill.context_too_large",
            session = %session.session_id,
            skill = skill_name,
            version = %version,
            size,
        );
        state.last_error = Some(format!(
            "rendered hook context exceeds the safe limit ({size} UTF-16 code units)"
        ));
        session.persistent_skill = Some(state);
        lock.save(&session)?;
        return Ok(None);
    }

    if current_part + 1 == parts.len() {
        state.version_in_context = Some(version.clone());
        state.context_skill_name = Some(skill_name.to_owned());
        state.injected_at = Some(Utc::now());
        state.delivery = None;
    } else {
        state.delivery = Some(PersistentSkillDelivery {
            version: version.clone(),
            budget,
            next_part: current_part + 1,
            parts: parts.len(),
        });
    }
    session.persistent_skill = Some(state);
    lock.save(&session)?;
    tracing::info!(
        event = "agent.persistent_skill.injected",
        session = %session.session_id,
        skill = skill_name,
        version = %version,
        reason,
        part = current_part + 1,
        parts = parts.len(),
        size,
    );
    Ok(Some(full_context))
}

fn is_eligible(event: HookEvent, input: &HookInput) -> bool {
    input.engine == Engine::Claude
        && input.agent_id.is_none()
        && matches!(
            event,
            HookEvent::SessionStart | HookEvent::UserPromptSubmit | HookEvent::PostToolUse
        )
}

fn clears_context_on_session_start(event: HookEvent, source: Option<&str>) -> bool {
    event == HookEvent::SessionStart
        && matches!(source, Some("startup" | "clear" | "fork" | "compact"))
}

fn is_native_invocation(event: HookEvent, input: &HookInput, skill_name: &str) -> bool {
    match event {
        HookEvent::PostToolUse if input.tool_name.as_deref() == Some("Skill") => {
            input
                .tool_input
                .as_ref()
                .and_then(|tool_input| tool_input.skill.as_deref())
                == Some(skill_name)
        }
        HookEvent::UserPromptSubmit => {
            input
                .prompt
                .as_deref()
                .and_then(|prompt| prompt_skill::leading_prompt_skill(Engine::Claude, prompt))
                == Some(skill_name)
        }
        _ => false,
    }
}

fn injection_reason(
    event: HookEvent,
    source: Option<&str>,
    state: &PersistentSkillState,
    skill_name: &str,
    version: &str,
) -> Option<&'static str> {
    if state
        .delivery
        .as_ref()
        .is_some_and(|delivery| delivery.version != version)
    {
        return Some("version_changed_during_delivery");
    }
    if state
        .context_skill_name
        .as_deref()
        .is_some_and(|current| current != skill_name)
    {
        return Some("role_changed");
    }
    if event == HookEvent::SessionStart {
        if source == Some("resume") {
            if state.version_in_context.as_deref() != Some(version) {
                return Some("resume_context_missing");
            }
        } else {
            return Some("session_start_context_missing");
        }
    }
    if state
        .delivery
        .as_ref()
        .is_some_and(|delivery| delivery.version == version)
    {
        return Some("pending_part");
    }
    if state.version_in_context.as_deref() != Some(version) {
        return Some(if state.version_in_context.is_some() {
            "version_changed"
        } else {
            "context_missing"
        });
    }
    None
}

fn empty_state(skill_name: &str) -> PersistentSkillState {
    PersistentSkillState {
        skill_name: skill_name.to_owned(),
        skill_path: None,
        version_in_context: None,
        context_skill_name: None,
        injected_at: None,
        delivery: None,
        last_error: None,
    }
}

fn ended_notice(state: &PersistentSkillState) -> Option<String> {
    (state.version_in_context.is_some() || state.delivery.is_some()).then(|| {
        format!(
            "The persistent role skill `{}` has ended.",
            state
                .context_skill_name
                .as_deref()
                .unwrap_or(&state.skill_name)
        )
    })
}

fn trace_role_ended(session_id: &str, state: &PersistentSkillState, reason: &str) {
    tracing::info!(
        event = "agent.persistent_skill.role_ended",
        session = session_id,
        skill = state
            .context_skill_name
            .as_deref()
            .unwrap_or(&state.skill_name),
        reason,
    );
}

fn context_parts(base_context: &str, addition: Option<&str>) -> String {
    match (
        base_context.is_empty(),
        addition.filter(|text| !text.is_empty()),
    ) {
        (true, Some(addition)) => addition.to_owned(),
        (false, Some(addition)) => {
            let mut combined = String::with_capacity(base_context.len() + addition.len() + 2);
            combined.push_str(base_context);
            combined.push('\n');
            combined.push('\n');
            combined.push_str(addition);
            combined
        }
        (false, None) => base_context.to_owned(),
        (true, None) => String::new(),
    }
}

fn append_context(base_context: &str, addition: Option<&str>) -> Option<String> {
    addition
        .filter(|text| !text.is_empty())
        .map(|addition| context_parts(base_context, Some(addition)))
}

fn utf16_len(value: &str) -> usize {
    value.encode_utf16().count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::test_support::deferred_stop_delegate;
    use crate::shared::config::{AgentWorkTypeColor, AgentWorkTypeConfig, AgentWorkTypeNamedColor};
    use rstest::{fixture, rstest};
    use std::collections::HashMap;
    use std::fs;
    use tempfile::TempDir;

    struct PersistentFixture {
        worktree: TempDir,
        sessions_dir: TempDir,
        agent_config: config::AgentConfig,
        input: HookInput,
    }

    #[fixture]
    fn persistent_fixture() -> PersistentFixture {
        let worktree = TempDir::new().expect("worktree should be created");
        fs::write(worktree.path().join(".git"), "").expect("git marker should be written");
        let skill_path = worktree.path().join(".claude/skills/sample-role/SKILL.md");
        fs::create_dir_all(skill_path.parent().expect("skill should have a parent"))
            .expect("skill directory should be created");
        fs::write(&skill_path, "Keep the sample role active.\n").expect("skill should be written");

        let mut session = deferred_stop_delegate();
        session.session_id = "fixture-session".to_owned();
        session.cwd = worktree.path().to_path_buf();
        session.engine = Engine::Claude;
        session.work_type = Some("sample-role".to_owned());
        let sessions_dir = TempDir::new().expect("session store should be created");
        store::save_session_to(sessions_dir.path(), &session)
            .expect("fixture session should be saved");

        let agent_config = config::AgentConfig {
            work_types: HashMap::from([(
                "sample-role".to_owned(),
                AgentWorkTypeConfig {
                    icon: "◆".to_owned(),
                    color: AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Cyan),
                    nav_label: None,
                    persistent: true,
                },
            )]),
            ..config::AgentConfig::default()
        };
        let input: HookInput = serde_json::from_value(serde_json::json!({
            "session_id": "fixture-session",
            "cwd": worktree.path(),
            "engine": "claude",
            "source": "startup",
        }))
        .expect("hook input should deserialize");

        PersistentFixture {
            worktree,
            sessions_dir,
            agent_config,
            input,
        }
    }

    fn state(version: Option<&str>) -> PersistentSkillState {
        PersistentSkillState {
            skill_name: "sample-role".to_owned(),
            skill_path: None,
            version_in_context: version.map(str::to_owned),
            context_skill_name: version.map(|_| "sample-role".to_owned()),
            injected_at: None,
            delivery: None,
            last_error: None,
        }
    }

    fn work_type_persistence(agent_config: &config::AgentConfig, name: &str) -> Option<bool> {
        agent_config
            .work_type(name)
            .map(|work_type| work_type.persistent)
    }

    fn saved_state(fixture: &PersistentFixture) -> (Option<PersistentSkillState>, bool) {
        let saved = store::load_session_from(fixture.sessions_dir.path(), "fixture-session")
            .expect("session should load")
            .expect("session should exist");
        let mut state = saved.persistent_skill;
        let injected_at = state
            .as_ref()
            .is_some_and(|state| state.injected_at.is_some());
        if let Some(state) = state.as_mut() {
            state.injected_at = None;
        }
        (state, injected_at)
    }

    fn expected_context(
        fixture: &PersistentFixture,
        version: &str,
        body: &str,
        base_context: &str,
    ) -> String {
        let version_prefix = &version[..12];
        let base_directory = fixture
            .worktree
            .path()
            .join(".claude/skills/sample-role")
            .display()
            .to_string();
        let skill_context = indoc::formatdoc! {"
            Persistent role skill `sample-role` (sha256 {version_prefix}). This is the current SKILL.md defining the session's ongoing role. It supersedes every earlier copy of this skill in the conversation, including copies re-attached after compaction. Using other skills temporarily or delegating to subagents does not end this role.
            Base directory for this skill: {base_directory}

            {body}"
        };
        context_parts(base_context, Some(&skill_context))
    }

    #[rstest]
    #[case::startup("startup", false, true)]
    #[case::clear("clear", true, true)]
    #[case::fork("fork", true, true)]
    #[case::compact("compact", true, true)]
    #[case::resume_missing("resume", false, true)]
    #[case::resume_current("resume", true, false)]
    fn session_start_restores_persistent_context_when_needed(
        persistent_fixture: PersistentFixture,
        #[case] source: &str,
        #[case] version_is_current: bool,
        #[case] expected_injection: bool,
    ) {
        let skill_path = persistent_fixture
            .worktree
            .path()
            .join(".claude/skills/sample-role/SKILL.md");
        let version = render::version("Keep the sample role active.\n", &skill_path);
        let mut session =
            store::load_session_from(persistent_fixture.sessions_dir.path(), "fixture-session")
                .expect("session should load")
                .expect("session should exist");
        session.persistent_skill = Some(state(version_is_current.then_some(version.as_str())));
        store::save_session_to(persistent_fixture.sessions_dir.path(), &session)
            .expect("session state should save");
        let mut input = persistent_fixture.input.clone();
        input.source = Some(source.to_owned());
        let expected_context = expected_context(
            &persistent_fixture,
            &version,
            "Keep the sample role active.\n",
            "",
        );

        let context = prepare_hook_context_in(
            persistent_fixture.sessions_dir.path(),
            HookEvent::SessionStart,
            &input,
            "",
            |name| work_type_persistence(&persistent_fixture.agent_config, name),
            None,
            None,
        )
        .expect("session start should prepare persistent context");
        let saved_state = saved_state(&persistent_fixture);

        assert_eq!(
            (context, saved_state),
            (
                expected_injection.then_some(expected_context),
                (
                    Some(PersistentSkillState {
                        skill_name: "sample-role".to_owned(),
                        skill_path: Some(skill_path),
                        version_in_context: Some(version),
                        context_skill_name: Some("sample-role".to_owned()),
                        injected_at: None,
                        delivery: None,
                        last_error: None,
                    }),
                    expected_injection,
                ),
            ),
        );
    }

    #[rstest]
    fn injects_and_records_the_current_skill_for_a_persistent_role(
        persistent_fixture: PersistentFixture,
    ) {
        let skill_path = persistent_fixture
            .worktree
            .path()
            .join(".claude/skills/sample-role/SKILL.md");
        let version = render::version("Keep the sample role active.\n", &skill_path);
        let expected_context = expected_context(
            &persistent_fixture,
            &version,
            "Keep the sample role active.\n",
            "Existing context.",
        );
        let mut resolved_cwd = None;
        let actual_context = prepare_hook_context_in_with_resolver(
            persistent_fixture.sessions_dir.path(),
            HookEvent::UserPromptSubmit,
            &persistent_fixture.input,
            "Existing context.",
            |cwd, name| {
                resolved_cwd = Some(cwd.to_path_buf());
                work_type_persistence(&persistent_fixture.agent_config, name)
            },
            None,
            None,
        )
        .expect("persistent role should inject");
        let saved_state = saved_state(&persistent_fixture);

        assert_eq!(
            (actual_context, saved_state, resolved_cwd),
            (
                Some(expected_context),
                (
                    Some(PersistentSkillState {
                        skill_name: "sample-role".to_owned(),
                        skill_path: Some(skill_path),
                        version_in_context: Some(version),
                        context_skill_name: Some("sample-role".to_owned()),
                        injected_at: None,
                        delivery: None,
                        last_error: None,
                    }),
                    true,
                ),
                Some(persistent_fixture.worktree.path().to_path_buf()),
            ),
        );
    }

    #[rstest]
    fn reinjects_the_current_skill_contents_after_the_file_changes(
        persistent_fixture: PersistentFixture,
    ) {
        let skill_path = persistent_fixture
            .worktree
            .path()
            .join(".claude/skills/sample-role/SKILL.md");
        let old_contents = "Keep the sample role active.\n";
        let new_contents = "Use the revised sample role.\n";
        let old_version = render::version(old_contents, &skill_path);
        let new_version = render::version(new_contents, &skill_path);
        let mut session =
            store::load_session_from(persistent_fixture.sessions_dir.path(), "fixture-session")
                .expect("session should load")
                .expect("session should exist");
        session.persistent_skill = Some(PersistentSkillState {
            skill_name: "sample-role".to_owned(),
            skill_path: Some(skill_path.clone()),
            version_in_context: Some(old_version),
            context_skill_name: Some("sample-role".to_owned()),
            injected_at: None,
            delivery: None,
            last_error: None,
        });
        store::save_session_to(persistent_fixture.sessions_dir.path(), &session)
            .expect("previous skill state should save");
        fs::write(&skill_path, new_contents).expect("updated skill should be written");
        let expected_context =
            expected_context(&persistent_fixture, &new_version, new_contents, "");

        let context = prepare_hook_context_in(
            persistent_fixture.sessions_dir.path(),
            HookEvent::UserPromptSubmit,
            &persistent_fixture.input,
            "",
            |name| work_type_persistence(&persistent_fixture.agent_config, name),
            None,
            None,
        )
        .expect("changed skill should be reinjected");
        let saved_state = saved_state(&persistent_fixture);

        assert_eq!(
            (context, saved_state),
            (
                Some(expected_context),
                (
                    Some(PersistentSkillState {
                        skill_name: "sample-role".to_owned(),
                        skill_path: Some(skill_path),
                        version_in_context: Some(new_version),
                        context_skill_name: Some("sample-role".to_owned()),
                        injected_at: None,
                        delivery: None,
                        last_error: None,
                    }),
                    true,
                ),
            ),
        );
    }

    #[rstest]
    fn native_role_invocation_records_the_loaded_skill_without_repeating_it(
        persistent_fixture: PersistentFixture,
    ) {
        let skill_path = persistent_fixture
            .worktree
            .path()
            .join(".claude/skills/sample-role/SKILL.md");
        let version = render::version("Keep the sample role active.\n", &skill_path);
        let mut input = persistent_fixture.input.clone();
        input.tool_name = Some("Skill".to_owned());
        input.tool_input = Some(
            serde_json::from_value(serde_json::json!({"skill": "sample-role"}))
                .expect("skill input should deserialize"),
        );

        let context = prepare_hook_context_in(
            persistent_fixture.sessions_dir.path(),
            HookEvent::PostToolUse,
            &input,
            "",
            |name| work_type_persistence(&persistent_fixture.agent_config, name),
            None,
            None,
        )
        .expect("native skill invocation should record its version");
        let saved_state = saved_state(&persistent_fixture);

        assert_eq!(
            (context, saved_state),
            (
                None,
                (
                    Some(PersistentSkillState {
                        skill_name: "sample-role".to_owned(),
                        skill_path: Some(skill_path),
                        version_in_context: Some(version),
                        context_skill_name: Some("sample-role".to_owned()),
                        injected_at: None,
                        delivery: None,
                        last_error: None,
                    }),
                    true,
                ),
            ),
        );
    }

    #[rstest]
    fn non_persistent_work_type_keeps_existing_hook_behavior(
        persistent_fixture: PersistentFixture,
    ) {
        let mut agent_config = persistent_fixture.agent_config;
        agent_config
            .work_types
            .get_mut("sample-role")
            .expect("fixture work type should exist")
            .persistent = false;
        let mut session =
            store::load_session_from(persistent_fixture.sessions_dir.path(), "fixture-session")
                .expect("session should load")
                .expect("session should exist");
        session.persistent_skill = Some(state(Some("previous-version")));
        store::save_session_to(persistent_fixture.sessions_dir.path(), &session)
            .expect("previous persistent state should save");

        let (context, events) =
            crate::shared::testing::capture_json_events(tracing::Level::INFO, || {
                prepare_hook_context_in(
                    persistent_fixture.sessions_dir.path(),
                    HookEvent::UserPromptSubmit,
                    &persistent_fixture.input,
                    "",
                    |name| work_type_persistence(&agent_config, name),
                    None,
                    None,
                )
            });
        let context = context.expect("ordinary work type should not inject context");
        let saved =
            store::load_session_from(persistent_fixture.sessions_dir.path(), "fixture-session")
                .expect("session should load")
                .expect("session should exist");

        assert_eq!(
            (context, saved.persistent_skill, events),
            (
                None,
                None,
                vec![serde_json::json!({
                    "event": "agent.persistent_skill.state_cleared",
                    "session": "fixture-session",
                    "skill": "sample-role",
                    "reason": "persistent_disabled",
                })],
            ),
        );
    }

    #[rstest]
    fn resolve_failure_records_error_without_clearing_delivered_context(
        persistent_fixture: PersistentFixture,
    ) {
        let skill_path = persistent_fixture
            .worktree
            .path()
            .join(".claude/skills/sample-role/SKILL.md");
        let content = "Keep the sample role active.\n";
        let version = render::version(content, &skill_path);
        let first_context = prepare_hook_context_in(
            persistent_fixture.sessions_dir.path(),
            HookEvent::UserPromptSubmit,
            &persistent_fixture.input,
            "",
            |name| work_type_persistence(&persistent_fixture.agent_config, name),
            None,
            None,
        )
        .expect("initial role should inject");
        fs::remove_file(&skill_path).expect("skill should be removed");

        let context = prepare_hook_context_in(
            persistent_fixture.sessions_dir.path(),
            HookEvent::PostToolUse,
            &persistent_fixture.input,
            "",
            |name| work_type_persistence(&persistent_fixture.agent_config, name),
            None,
            None,
        )
        .expect("missing skill should be recorded without failing the hook");
        let saved_state = saved_state(&persistent_fixture);
        let expected_error = format!(
            "persistent skill `sample-role` was not found; searched paths:\n  - {}/.claude/skills/sample-role/SKILL.md",
            persistent_fixture.worktree.path().display(),
        );

        assert_eq!(
            (first_context, context, saved_state),
            (
                Some(expected_context(&persistent_fixture, &version, content, "",)),
                None,
                (
                    Some(PersistentSkillState {
                        skill_name: "sample-role".to_owned(),
                        skill_path: Some(skill_path),
                        version_in_context: Some(version),
                        context_skill_name: Some("sample-role".to_owned()),
                        injected_at: None,
                        delivery: None,
                        last_error: Some(expected_error),
                    }),
                    true,
                ),
            ),
        );
    }

    #[rstest]
    fn does_not_repeat_an_unchanged_skill_or_inject_it_into_a_subagent(
        persistent_fixture: PersistentFixture,
    ) {
        prepare_hook_context_in(
            persistent_fixture.sessions_dir.path(),
            HookEvent::UserPromptSubmit,
            &persistent_fixture.input,
            "",
            |name| work_type_persistence(&persistent_fixture.agent_config, name),
            None,
            None,
        )
        .expect("first hook should inject");

        let unchanged_context = prepare_hook_context_in(
            persistent_fixture.sessions_dir.path(),
            HookEvent::PostToolUse,
            &persistent_fixture.input,
            "",
            |name| work_type_persistence(&persistent_fixture.agent_config, name),
            None,
            None,
        )
        .expect("unchanged skill should not inject");

        let before_subagent =
            store::load_session_from(persistent_fixture.sessions_dir.path(), "fixture-session")
                .expect("session should load")
                .expect("session should exist")
                .persistent_skill;
        let mut subagent_input = persistent_fixture.input;
        subagent_input.agent_id = Some("fixture-agent".to_owned());
        let subagent_context = prepare_hook_context_in(
            persistent_fixture.sessions_dir.path(),
            HookEvent::PostToolUse,
            &subagent_input,
            "",
            |name| work_type_persistence(&persistent_fixture.agent_config, name),
            None,
            None,
        )
        .expect("subagent hook should be ignored");
        let after_subagent =
            store::load_session_from(persistent_fixture.sessions_dir.path(), "fixture-session")
                .expect("session should load")
                .expect("session should exist")
                .persistent_skill;

        assert_eq!(
            (unchanged_context, subagent_context, after_subagent,),
            (None, None, before_subagent),
        );
    }

    #[rstest]
    #[case::delivered(false)]
    #[case::partially_delivered(true)]
    fn ending_a_delivered_role_clears_state_and_adds_a_notice(
        persistent_fixture: PersistentFixture,
        #[case] partially_delivered: bool,
    ) {
        let skill_path = persistent_fixture
            .worktree
            .path()
            .join(".claude/skills/sample-role/SKILL.md");
        let version = render::version("Keep the sample role active.\n", &skill_path);
        let mut session =
            store::load_session_from(persistent_fixture.sessions_dir.path(), "fixture-session")
                .expect("session should load")
                .expect("session should exist");
        session.work_type = Some("temporary-skill".to_owned());
        session.persistent_skill = Some(PersistentSkillState {
            skill_name: "sample-role".to_owned(),
            skill_path: None,
            version_in_context: (!partially_delivered).then_some(version.clone()),
            context_skill_name: (!partially_delivered).then(|| "sample-role".to_owned()),
            injected_at: None,
            delivery: partially_delivered.then_some(PersistentSkillDelivery {
                version,
                budget: 9_000,
                next_part: 1,
                parts: 2,
            }),
            last_error: None,
        });
        store::save_session_to(persistent_fixture.sessions_dir.path(), &session)
            .expect("session update should save");

        let (context, events) =
            crate::shared::testing::capture_json_events(tracing::Level::INFO, || {
                prepare_hook_context_in(
                    persistent_fixture.sessions_dir.path(),
                    HookEvent::UserPromptSubmit,
                    &persistent_fixture.input,
                    "Existing context.",
                    |_| None,
                    None,
                    None,
                )
            });
        let context = context.expect("role end should be recorded");
        let saved =
            store::load_session_from(persistent_fixture.sessions_dir.path(), "fixture-session")
                .expect("session should load")
                .expect("session should exist");

        assert_eq!(
            (context, saved.persistent_skill, events),
            (
                Some(context_parts(
                    "Existing context.",
                    Some("The persistent role skill `sample-role` has ended."),
                )),
                None,
                vec![
                    serde_json::json!({
                        "event": "agent.persistent_skill.role_ended",
                        "session": "fixture-session",
                        "skill": "sample-role",
                        "reason": "work_type_changed",
                    }),
                    serde_json::json!({
                        "event": "agent.persistent_skill.state_cleared",
                        "session": "fixture-session",
                        "skill": "sample-role",
                        "reason": "work_type_not_persistent",
                    }),
                ],
            ),
        );
    }

    #[rstest]
    #[case::startup("startup", true)]
    #[case::clear("clear", true)]
    #[case::fork("fork", true)]
    #[case::compact("compact", true)]
    #[case::resume("resume", false)]
    fn resolve_failure_clears_context_only_after_session_start_rebuild(
        persistent_fixture: PersistentFixture,
        #[case] source: &str,
        #[case] should_clear_context: bool,
    ) {
        let skill_path = persistent_fixture
            .worktree
            .path()
            .join(".claude/skills/sample-role/SKILL.md");
        let error = format!(
            "persistent skill `sample-role` was not found; searched paths:\n  - {}/.claude/skills/sample-role/SKILL.md",
            persistent_fixture.worktree.path().display(),
        );
        let mut session =
            store::load_session_from(persistent_fixture.sessions_dir.path(), "fixture-session")
                .expect("session should load")
                .expect("session should exist");
        session.persistent_skill = Some(PersistentSkillState {
            skill_name: "sample-role".to_owned(),
            skill_path: Some(skill_path.clone()),
            version_in_context: Some("previous-version".to_owned()),
            context_skill_name: Some("sample-role".to_owned()),
            injected_at: None,
            delivery: Some(PersistentSkillDelivery {
                version: "previous-version".to_owned(),
                budget: 9_000,
                next_part: 1,
                parts: 2,
            }),
            last_error: None,
        });
        store::save_session_to(persistent_fixture.sessions_dir.path(), &session)
            .expect("previous persistent state should save");
        fs::remove_file(&skill_path).expect("skill file should be removed");
        let mut input = persistent_fixture.input.clone();
        input.source = Some(source.to_owned());

        let context = prepare_hook_context_in(
            persistent_fixture.sessions_dir.path(),
            HookEvent::SessionStart,
            &input,
            "",
            |name| work_type_persistence(&persistent_fixture.agent_config, name),
            None,
            None,
        )
        .expect("missing skill should not fail the hook");
        let (saved, injected_at) = saved_state(&persistent_fixture);
        let mut expected_state = PersistentSkillState {
            skill_name: "sample-role".to_owned(),
            skill_path: Some(skill_path),
            version_in_context: Some("previous-version".to_owned()),
            context_skill_name: Some("sample-role".to_owned()),
            injected_at: None,
            delivery: Some(PersistentSkillDelivery {
                version: "previous-version".to_owned(),
                budget: 9_000,
                next_part: 1,
                parts: 2,
            }),
            last_error: Some(error),
        };
        if should_clear_context {
            expected_state.version_in_context = None;
            expected_state.context_skill_name = None;
            expected_state.delivery = None;
        }

        assert_eq!(
            (context, saved, injected_at),
            (None, Some(expected_state), false),
        );
    }

    #[rstest]
    fn skips_repeated_resolve_failure_warnings_and_state_writes(
        persistent_fixture: PersistentFixture,
    ) {
        let skill_path = persistent_fixture
            .worktree
            .path()
            .join(".claude/skills/sample-role/SKILL.md");
        fs::remove_file(&skill_path).expect("skill file should be removed");
        let (first_context, first_warnings) =
            crate::shared::testing::capture_json_events(tracing::Level::WARN, || {
                prepare_hook_context_in(
                    persistent_fixture.sessions_dir.path(),
                    HookEvent::PostToolUse,
                    &persistent_fixture.input,
                    "",
                    |name| work_type_persistence(&persistent_fixture.agent_config, name),
                    None,
                    None,
                )
            });
        let first_state = saved_state(&persistent_fixture);
        let connection =
            rusqlite::Connection::open(persistent_fixture.sessions_dir.path().join("sessions.db"))
                .expect("session database should open");
        connection
            .execute_batch(
                "CREATE TRIGGER reject_repeated_persistent_skill_state_write
                 BEFORE UPDATE OF data ON sessions
                 BEGIN SELECT RAISE(ABORT, 'repeated state write'); END;",
            )
            .expect("state-write trigger should be installed");

        let (repeated_context, repeated_warnings) =
            crate::shared::testing::capture_json_events(tracing::Level::WARN, || {
                prepare_hook_context_in(
                    persistent_fixture.sessions_dir.path(),
                    HookEvent::PostToolUse,
                    &persistent_fixture.input,
                    "",
                    |name| work_type_persistence(&persistent_fixture.agent_config, name),
                    None,
                    None,
                )
            });
        let repeated_state = saved_state(&persistent_fixture);
        drop(connection);

        assert_eq!(
            (
                first_context.map_err(|error| error.to_string()),
                first_warnings,
                repeated_context.map_err(|error| error.to_string()),
                repeated_warnings,
                repeated_state,
            ),
            (
                Ok(None),
                vec![serde_json::json!({
                    "event": "agent.persistent_skill.resolve_failed",
                    "session": "fixture-session",
                    "skill": "sample-role",
                    "error": first_state
                        .0
                        .as_ref()
                        .and_then(|state| state.last_error.clone())
                        .expect("first failure should save its error"),
                })],
                Ok(None),
                Vec::new(),
                first_state,
            ),
        );
    }

    #[rstest]
    fn multipart_delivery_keeps_a_stable_budget_across_hook_contexts(
        mut persistent_fixture: PersistentFixture,
    ) {
        let skill_path = persistent_fixture
            .worktree
            .path()
            .join(".claude/skills/sample-role/SKILL.md");
        fs::write(
            &skill_path,
            "A complete sample instruction line.\n".repeat(1_200),
        )
        .expect("large skill should be written");
        let content = "A complete sample instruction line.\n".repeat(1_200);
        let skill_version = render::version(&content, &skill_path);
        let initial_parts = render::render_parts(
            "sample-role",
            &skill_version,
            &skill_path,
            "fixture-session",
            &content,
            ADDITIONAL_CONTEXT_LIMIT - CONTEXT_SAFETY_MARGIN,
        )
        .expect("skill should split within the initial budget");
        let stable_parts = render::render_parts(
            "sample-role",
            &skill_version,
            &skill_path,
            "fixture-session",
            &content,
            ADDITIONAL_CONTEXT_LIMIT - CONTEXT_SAFETY_MARGIN - 1_000 - 2,
        )
        .expect("skill should split within the resumed budget");
        let initial = prepare_hook_context_in(
            persistent_fixture.sessions_dir.path(),
            HookEvent::UserPromptSubmit,
            &persistent_fixture.input,
            "",
            |name| work_type_persistence(&persistent_fixture.agent_config, name),
            None,
            None,
        )
        .expect("first part should be delivered")
        .expect("first part should have context");
        persistent_fixture.input.source = Some("resume".to_owned());
        let resumed = prepare_hook_context_in(
            persistent_fixture.sessions_dir.path(),
            HookEvent::SessionStart,
            &persistent_fixture.input,
            &"X".repeat(1_000),
            |name| work_type_persistence(&persistent_fixture.agent_config, name),
            None,
            None,
        )
        .expect("resumed part should be delivered")
        .expect("resumed part should have context");
        let after_resume =
            store::load_session_from(persistent_fixture.sessions_dir.path(), "fixture-session")
                .expect("session should load")
                .expect("session should exist");
        let resume_delivery = after_resume
            .persistent_skill
            .as_ref()
            .and_then(|state| state.delivery.as_ref())
            .cloned();
        persistent_fixture.input.source = None;
        let next = prepare_hook_context_in(
            persistent_fixture.sessions_dir.path(),
            HookEvent::PostToolUse,
            &persistent_fixture.input,
            "",
            |name| work_type_persistence(&persistent_fixture.agent_config, name),
            None,
            None,
        )
        .expect("next part should be delivered")
        .expect("next part should have context");
        let after_next =
            store::load_session_from(persistent_fixture.sessions_dir.path(), "fixture-session")
                .expect("session should load")
                .expect("session should exist");
        let next_delivery = after_next
            .persistent_skill
            .as_ref()
            .and_then(|state| state.delivery.as_ref())
            .cloned();

        assert_eq!(
            (initial, resume_delivery, resumed, next_delivery, next),
            (
                initial_parts[0].clone(),
                Some(PersistentSkillDelivery {
                    version: skill_version.clone(),
                    budget: 8_498,
                    next_part: 1,
                    parts: stable_parts.len(),
                }),
                context_parts(&"X".repeat(1_000), Some(&stable_parts[0])),
                Some(PersistentSkillDelivery {
                    version: skill_version,
                    budget: 8_498,
                    next_part: 2,
                    parts: stable_parts.len(),
                }),
                stable_parts[1].clone(),
            ),
        );
    }

    #[rstest]
    fn hook_context_budget_includes_the_separator_for_existing_context(
        persistent_fixture: PersistentFixture,
    ) {
        let skill_path = persistent_fixture
            .worktree
            .path()
            .join(".claude/skills/sample-role/SKILL.md");
        let content = "x\n".repeat(6_000);
        fs::write(&skill_path, &content).expect("large skill should be written");
        let version = render::version(&content, &skill_path);
        let prefix_context = "P";
        let budget = ADDITIONAL_CONTEXT_LIMIT
            - CONTEXT_SAFETY_MARGIN
            - utf16_len(prefix_context)
            - CONTEXT_SEPARATOR_UTF16_LEN;
        let parts = render::render_parts(
            "sample-role",
            &version,
            &skill_path,
            "fixture-session",
            &content,
            budget,
        )
        .expect("skill should split within the reduced budget");
        let context = prepare_hook_context_in(
            persistent_fixture.sessions_dir.path(),
            HookEvent::UserPromptSubmit,
            &persistent_fixture.input,
            prefix_context,
            |name| work_type_persistence(&persistent_fixture.agent_config, name),
            None,
            None,
        )
        .expect("skill should fit beside existing context");
        let context_size_is_safe = context.as_deref().is_some_and(|context| {
            utf16_len(context) <= ADDITIONAL_CONTEXT_LIMIT - CONTEXT_SAFETY_MARGIN
        });
        let delivery =
            store::load_session_from(persistent_fixture.sessions_dir.path(), "fixture-session")
                .expect("session should load")
                .expect("session should exist")
                .persistent_skill
                .and_then(|state| state.delivery);

        assert_eq!(
            (context, context_size_is_safe, delivery),
            (
                Some(context_parts(prefix_context, Some(&parts[0]))),
                true,
                Some(PersistentSkillDelivery {
                    version,
                    budget,
                    next_part: 1,
                    parts: parts.len(),
                }),
            ),
        );
    }

    #[rstest]
    fn preparation_failure_warns_and_returns_no_persistent_context(
        persistent_fixture: PersistentFixture,
    ) {
        let (context, warnings) =
            crate::shared::testing::capture_json_events(tracing::Level::WARN, || {
                prepare_hook_context_best_effort(
                    HookEvent::SessionStart,
                    &persistent_fixture.input,
                    || Err(anyhow::anyhow!("fixture storage failure")),
                )
            });

        assert_eq!(
            (context, warnings),
            (
                None,
                vec![serde_json::json!({
                    "event": "agent.persistent_skill.prepare_failed",
                    "session": "fixture-session",
                    "hook_event": "SessionStart",
                    "error": "fixture storage failure",
                })],
            ),
        );
    }
}
