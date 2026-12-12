use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use clap::{Args, Subcommand};
use serde::Serialize;

use super::error::CcError;
use super::hook;
use super::store;
use super::types::{Engine, PersistentSkillState, Session};
use crate::shared::config::{self, AgentWorkTypeConfig, Config};
use crate::shared::dirs;
use crate::shared::env_var::EnvVars;

#[derive(Subcommand, Clone, PartialEq, Eq)]
pub enum WorkTypeCommands {
    /// Assign a configured work type to a session
    Set(SetArgs),
    /// Clear a session's work type
    Clear(SessionArgs),
    /// Show a session's work type and persistent skill delivery state
    Show(ShowArgs),
}

#[derive(Args, Clone, PartialEq, Eq)]
pub struct SetArgs {
    /// Configured work type name
    pub name: String,
    /// Session ID (defaults to the calling session)
    #[arg(long)]
    pub session: Option<String>,
}

#[derive(Args, Clone, PartialEq, Eq)]
pub struct SessionArgs {
    /// Session ID (defaults to the calling session)
    #[arg(long)]
    pub session: Option<String>,
}

#[derive(Args, Clone, PartialEq, Eq)]
pub struct ShowArgs {
    /// Session ID (defaults to the calling session)
    #[arg(long)]
    pub session: Option<String>,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WorkTypeDeliveryStatus {
    NotPersistent,
    Ending,
    UnsupportedEngine,
    Error,
    Delivering,
    Pending,
    Applied,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct WorkTypeStatus {
    pub session_id: String,
    pub engine: Engine,
    pub work_type: Option<String>,
    pub pinned: bool,
    pub persistent: Option<bool>,
    pub current_skill_path: Option<String>,
    pub current_skill_version: Option<String>,
    pub version_in_context: Option<String>,
    pub context_skill_name: Option<String>,
    pub injected_at: Option<chrono::DateTime<chrono::Utc>>,
    pub delivery_next_part: Option<usize>,
    pub delivery_parts: Option<usize>,
    pub error: Option<String>,
    pub status: WorkTypeDeliveryStatus,
}

pub fn run(command: &WorkTypeCommands) -> Result<()> {
    match command {
        WorkTypeCommands::Set(args) => {
            let config = config::load_config()?;
            let sessions_dir = store::sessions_dir()?;
            let session_id = requested_session_id(args.session.as_deref())?;
            set_work_type_in(&sessions_dir, &session_id, &config, &args.name)?;
        }
        WorkTypeCommands::Clear(args) => {
            let sessions_dir = store::sessions_dir()?;
            let session_id = requested_session_id(args.session.as_deref())?;
            clear_work_type_in(&sessions_dir, &session_id)?;
        }
        WorkTypeCommands::Show(args) => {
            let config = config::load_config()?;
            let sessions_dir = store::sessions_dir()?;
            let session_id = requested_session_id(args.session.as_deref())?;
            let session = load_session_in(&sessions_dir, &session_id)?;
            let work_types = super::work_types::resolve_for_session(&config, &session.cwd);
            let config_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
                .filter(|path| !path.is_empty())
                .map(PathBuf::from);
            let home_dir = dirs::home_dir();
            let status = build_status(
                &session,
                &work_types,
                config_dir.as_deref(),
                home_dir.as_deref(),
            );
            print_status(&status, args.json)?;
        }
    }
    Ok(())
}

fn requested_session_id(session_id: Option<&str>) -> Result<String> {
    session_id
        .map(str::to_owned)
        .or_else(|| EnvVars::load().own_session_id())
        .ok_or_else(|| CcError::SelfSessionUnknown.into())
}

/// Assigns a configured work type under the session lock.
pub(crate) fn set_work_type_in(
    sessions_dir: &Path,
    session_id: &str,
    config: &Config,
    work_type: &str,
) -> Result<()> {
    update_session_in(sessions_dir, session_id, |session| {
        let available = super::work_types::resolve_for_session(config, &session.cwd);
        set_work_type_for_session(session, &available, work_type)
    })
}

/// Applies a work type that has already been resolved for a session.
pub(crate) fn set_work_type_for_session(
    session: &mut Session,
    available: &HashMap<String, AgentWorkTypeConfig>,
    work_type: &str,
) -> Result<()> {
    if !available.contains_key(work_type) {
        let mut names = available.keys().map(String::as_str).collect::<Vec<_>>();
        names.sort_unstable();
        let names = names.join(", ");
        bail!(
            "unknown work type `{work_type}`; available work types: {}",
            if names.is_empty() { "(none)" } else { &names }
        );
    }
    session.work_type = Some(work_type.to_owned());
    session.work_type_pinned = true;
    Ok(())
}

/// Clears the work type under the session lock.
pub(crate) fn clear_work_type_in(sessions_dir: &Path, session_id: &str) -> Result<()> {
    update_session_in(sessions_dir, session_id, |session| {
        session.work_type = None;
        session.work_type_pinned = false;
        Ok(())
    })
}

fn update_session_in(
    sessions_dir: &Path,
    session_id: &str,
    update: impl FnOnce(&mut Session) -> Result<()>,
) -> Result<()> {
    let current_id = store::resolve_current_session_id_from(sessions_dir, session_id)?;
    let lock = store::lock_session_for_update(sessions_dir, &current_id)?;
    let mut session = lock
        .load()?
        .ok_or_else(|| CcError::SessionNotFound(current_id.clone()))?;
    update(&mut session)?;
    lock.save(&session)
}

fn load_session_in(sessions_dir: &Path, session_id: &str) -> Result<Session> {
    let current_id = store::resolve_current_session_id_from(sessions_dir, session_id)?;
    store::load_session_from(sessions_dir, &current_id)?
        .ok_or_else(|| CcError::SessionNotFound(current_id).into())
}

/// Builds the same delivery status for CLI and watch-web callers.
pub(crate) fn build_status(
    session: &Session,
    work_types: &HashMap<String, AgentWorkTypeConfig>,
    config_dir: Option<&Path>,
    home_dir: Option<&Path>,
) -> WorkTypeStatus {
    let work_type_config = session
        .work_type
        .as_ref()
        .and_then(|name| work_types.get(name));
    let persistent = work_type_config.map(|entry| entry.persistent);
    let is_persistent = persistent == Some(true);
    let state = session.persistent_skill.as_ref();

    let current_skill = if is_persistent && session.engine == Engine::Claude {
        let name = session.work_type.as_deref().unwrap_or_default();
        Some(hook::resolve_skill_for_status(
            &session.cwd,
            name,
            config_dir,
            home_dir,
        ))
    } else {
        None
    };
    let resolve_error = current_skill
        .as_ref()
        .and_then(|resolved| resolved.as_ref().err())
        .map(|error| format!("{error:#}"));
    let (current_skill_path, current_skill_version) = match current_skill {
        Some(Ok((path, version))) => (Some(path.to_string_lossy().into_owned()), Some(version)),
        _ => (None, None),
    };
    let error = resolve_error.or_else(|| state.and_then(|state| state.last_error.clone()));
    let delivery = state.and_then(|state| state.delivery.as_ref());
    let status = derive_status(
        session.work_type.as_deref(),
        session.engine,
        is_persistent,
        state,
        current_skill_version.as_deref(),
        error.is_some(),
    );

    WorkTypeStatus {
        session_id: session.session_id.clone(),
        engine: session.engine,
        work_type: session.work_type.clone(),
        pinned: session.work_type_pinned,
        persistent,
        current_skill_path,
        current_skill_version,
        version_in_context: state.and_then(|state| state.version_in_context.clone()),
        context_skill_name: state.and_then(|state| state.context_skill_name.clone()),
        injected_at: state.and_then(|state| state.injected_at),
        delivery_next_part: delivery.map(|delivery| delivery.next_part.saturating_add(1)),
        delivery_parts: delivery.map(|delivery| delivery.parts),
        error,
        status,
    }
}

fn derive_status(
    work_type: Option<&str>,
    engine: Engine,
    is_persistent: bool,
    state: Option<&PersistentSkillState>,
    current_version: Option<&str>,
    has_error: bool,
) -> WorkTypeDeliveryStatus {
    if !is_persistent && state.is_none() {
        return WorkTypeDeliveryStatus::NotPersistent;
    }
    if state.is_some_and(|_| !is_persistent) {
        return WorkTypeDeliveryStatus::Ending;
    }
    if is_persistent && engine != Engine::Claude {
        return WorkTypeDeliveryStatus::UnsupportedEngine;
    }
    if has_error {
        return WorkTypeDeliveryStatus::Error;
    }
    if state.is_some_and(|state| Some(state.skill_name.as_str()) != work_type) {
        return WorkTypeDeliveryStatus::Pending;
    }
    if state.is_some_and(|state| {
        state
            .delivery
            .as_ref()
            .is_some_and(|delivery| delivery.next_part <= delivery.parts)
    }) {
        return WorkTypeDeliveryStatus::Delivering;
    }
    if let Some(state) = state {
        if state.context_skill_name.as_deref() != work_type
            || state.version_in_context.as_deref() != current_version
        {
            return WorkTypeDeliveryStatus::Pending;
        }
    } else if is_persistent {
        return WorkTypeDeliveryStatus::Pending;
    }
    WorkTypeDeliveryStatus::Applied
}

fn print_status(status: &WorkTypeStatus, json: bool) -> Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(status)?);
        return Ok(());
    }
    println!("session_id: {}", status.session_id);
    println!(
        "engine: {}",
        serde_json::to_value(status.engine)?.as_str().unwrap_or("")
    );
    println!("work_type: {}", display_option(status.work_type.as_deref()));
    println!("pinned: {}", status.pinned);
    println!(
        "persistent: {}",
        display_option(status.persistent.map(|value| value.to_string()).as_deref())
    );
    println!(
        "current_skill_path: {}",
        display_option(status.current_skill_path.as_deref())
    );
    println!(
        "current_skill_version: {}",
        display_option(status.current_skill_version.as_deref())
    );
    println!(
        "version_in_context: {}",
        display_option(status.version_in_context.as_deref())
    );
    println!(
        "context_skill_name: {}",
        display_option(status.context_skill_name.as_deref())
    );
    println!(
        "injected_at: {}",
        display_option(
            status
                .injected_at
                .as_ref()
                .map(|time| time.to_rfc3339())
                .as_deref()
        )
    );
    println!(
        "delivery: {}/{}",
        display_option(
            status
                .delivery_next_part
                .map(|part| part.to_string())
                .as_deref()
        ),
        display_option(
            status
                .delivery_parts
                .map(|parts| parts.to_string())
                .as_deref()
        )
    );
    println!("error: {}", display_option(status.error.as_deref()));
    println!(
        "status: {}",
        serde_json::to_value(status.status)?.as_str().unwrap_or("")
    );
    Ok(())
}

fn display_option(value: Option<&str>) -> &str {
    value.unwrap_or("null")
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use clap::Parser;
    use indoc::indoc;
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::*;
    use crate::commands::agent::types::{PersistentSkillDelivery, SessionStatus};
    use crate::commands::agent::{AgentCommands, store};
    use crate::shared::config::{AgentWorkTypeColor, AgentWorkTypeNamedColor};

    #[derive(Parser)]
    struct TestCli {
        #[command(subcommand)]
        command: AgentCommands,
    }

    #[derive(Debug, Clone, Copy)]
    enum MissingSessionOperation {
        Set,
        Clear,
        Show,
    }

    #[rstest]
    #[case::set(
        &["a", "work-type", "set", "sample-role", "--session", "sample-session"],
        AgentCommands::WorkType(WorkTypeCommands::Set(SetArgs {
            name: "sample-role".to_owned(),
            session: Some("sample-session".to_owned()),
        }))
    )]
    #[case::clear(
        &["a", "work-type", "clear"],
        AgentCommands::WorkType(WorkTypeCommands::Clear(SessionArgs { session: None }))
    )]
    #[case::show(
        &["a", "work-type", "show", "--session", "sample-session", "--json"],
        AgentCommands::WorkType(WorkTypeCommands::Show(ShowArgs {
            session: Some("sample-session".to_owned()),
            json: true,
        }))
    )]
    fn parses_work_type_commands(argv: &[&str], expected: AgentCommands) {
        let actual = TestCli::try_parse_from(argv.iter().copied())
            .expect("work type command should parse")
            .command;

        assert_eq!(actual, expected);
    }

    #[fixture]
    fn sessions_dir() -> (TempDir, PathBuf) {
        let temp = tempfile::tempdir().expect("temporary directory should be created");
        let dir = temp.path().join("sessions");
        (temp, dir)
    }

    fn session(session_id: &str) -> Session {
        Session {
            launch_id: None,
            session_id: session_id.to_owned(),
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/fixture/project"),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status: SessionStatus::Running,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: Default::default(),
            pending_agent_task_ids: Default::default(),
            pending_permission_agent_ids: Default::default(),
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            engine: Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    fn work_type(persistent: bool) -> AgentWorkTypeConfig {
        AgentWorkTypeConfig {
            icon: "R".to_owned(),
            color: AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Cyan),
            nav_label: None,
            persistent,
        }
    }

    fn config() -> Config {
        let mut config = Config::default();
        config.agent.work_types = HashMap::from([
            ("sample-role".to_owned(), work_type(true)),
            ("other-role".to_owned(), work_type(false)),
        ]);
        config
    }

    #[rstest]
    fn set_accepts_a_repository_specific_effective_work_type(sessions_dir: (TempDir, PathBuf)) {
        let (_temp, dir) = sessions_dir;
        let mut target = session("sample-session");
        target.persistent_skill = Some(PersistentSkillState {
            skill_name: "previous-role".to_owned(),
            skill_path: None,
            version_in_context: Some("old-version".to_owned()),
            context_skill_name: Some("previous-role".to_owned()),
            injected_at: None,
            delivery: None,
            last_error: None,
        });
        let mut expected = target.clone();
        expected.work_type = Some("repo-role".to_owned());
        expected.work_type_pinned = true;
        store::save_session_to(&dir, &target).expect("session should save");
        let effective_work_types = HashMap::from([("repo-role".to_owned(), work_type(true))]);

        let mut updated = store::load_session_from(&dir, "sample-session")
            .expect("session should load")
            .expect("session should exist");
        set_work_type_for_session(&mut updated, &effective_work_types, "repo-role")
            .expect("repository work type should be accepted");
        store::save_session_to(&dir, &updated).expect("updated session should save");
        let updated = store::load_session_from(&dir, "sample-session")
            .expect("session should load")
            .expect("session should exist");

        assert_eq!(
            serde_json::to_value(updated).expect("updated session should serialize"),
            serde_json::to_value(expected).expect("expected session should serialize"),
        );
    }

    #[rstest]
    fn set_lists_available_names_without_writing(sessions_dir: (TempDir, PathBuf)) {
        let (_temp, dir) = sessions_dir;
        let target = session("sample-session");
        store::save_session_to(&dir, &target).expect("session should save");
        let error = set_work_type_in(&dir, "sample-session", &config(), "unknown-role")
            .expect_err("unknown work type should fail");
        let updated = store::load_session_from(&dir, "sample-session")
            .expect("session should load")
            .expect("session should exist");

        assert_eq!(
            (
                error.to_string(),
                updated.work_type,
                updated.work_type_pinned
            ),
            (
                "unknown work type `unknown-role`; available work types: other-role, sample-role"
                    .to_owned(),
                None,
                false,
            ),
        );
    }

    fn persistent_state() -> Option<PersistentSkillState> {
        Some(PersistentSkillState {
            skill_name: "sample-role".to_owned(),
            skill_path: Some(PathBuf::from("/fixture/SKILL.md")),
            version_in_context: Some("saved-version".to_owned()),
            context_skill_name: Some("sample-role".to_owned()),
            injected_at: None,
            delivery: Some(PersistentSkillDelivery {
                version: "saved-version".to_owned(),
                budget: 100,
                next_part: 1,
                parts: 2,
            }),
            last_error: Some("saved-error".to_owned()),
        })
    }

    #[rstest]
    fn set_preserves_persistent_skill_state(sessions_dir: (TempDir, PathBuf)) {
        let (_temp, dir) = sessions_dir;
        let mut target = session("sample-session");
        target.persistent_skill = persistent_state();
        let mut expected = target.clone();
        expected.work_type = Some("sample-role".to_owned());
        expected.work_type_pinned = true;
        store::save_session_to(&dir, &target).expect("session should save");
        set_work_type_in(&dir, "sample-session", &config(), "sample-role")
            .expect("configured work type should set");
        let after_set = store::load_session_from(&dir, "sample-session")
            .expect("session should load")
            .expect("session should exist");

        assert_eq!(
            serde_json::to_value(after_set).expect("updated session should serialize"),
            serde_json::to_value(expected).expect("expected session should serialize"),
        );
    }

    #[rstest]
    fn clear_preserves_persistent_skill_state(sessions_dir: (TempDir, PathBuf)) {
        let (_temp, dir) = sessions_dir;
        let mut target = session("sample-session");
        target.work_type = Some("sample-role".to_owned());
        target.work_type_pinned = true;
        target.persistent_skill = persistent_state();
        let mut expected = target.clone();
        expected.work_type = None;
        expected.work_type_pinned = false;
        store::save_session_to(&dir, &target).expect("session should save");
        clear_work_type_in(&dir, "sample-session").expect("work type should clear");
        let after_clear = store::load_session_from(&dir, "sample-session")
            .expect("session should load")
            .expect("session should exist");

        assert_eq!(
            serde_json::to_value(after_clear).expect("updated session should serialize"),
            serde_json::to_value(expected).expect("expected session should serialize"),
        );
    }

    #[rstest]
    #[case::set(MissingSessionOperation::Set)]
    #[case::clear(MissingSessionOperation::Clear)]
    #[case::show(MissingSessionOperation::Show)]
    fn reports_missing_sessions_for_all_commands(
        #[case] operation: MissingSessionOperation,
        sessions_dir: (TempDir, PathBuf),
    ) {
        let (_temp, dir) = sessions_dir;
        std::fs::create_dir_all(&dir).expect("sessions directory should be created");
        let result = match operation {
            MissingSessionOperation::Set => {
                set_work_type_in(&dir, "sample-session", &config(), "sample-role")
            }
            MissingSessionOperation::Clear => clear_work_type_in(&dir, "sample-session"),
            MissingSessionOperation::Show => load_session_in(&dir, "sample-session").map(|_| ()),
        };

        assert_eq!(
            result.map_err(|error| error.to_string()),
            Err("Session not found: sample-session".to_owned()),
        );
    }

    #[fixture]
    fn role_skill_dir() -> TempDir {
        let temp = tempfile::tempdir().expect("temporary directory should be created");
        let skill_path = temp.path().join("skills/sample-role/SKILL.md");
        std::fs::create_dir_all(skill_path.parent().expect("skill parent should exist"))
            .expect("skill directory should be created");
        std::fs::write(
            skill_path,
            indoc! {"
                ---
                name: sample-role
                ---
                A fictional role definition.
            "},
        )
        .expect("skill file should be written");
        temp
    }

    #[rstest]
    #[case::not_persistent(
        None,
        false,
        Engine::Claude,
        None,
        None,
        None,
        None,
        None,
        WorkTypeDeliveryStatus::NotPersistent
    )]
    #[case::ending_for_non_persistent_work_type(
        Some("other-role"),
        false,
        Engine::Claude,
        Some("sample-role"),
        Some("sample-role"),
        Some("old-version"),
        None,
        None,
        WorkTypeDeliveryStatus::Ending
    )]
    #[case::ending_after_clear(
        None,
        false,
        Engine::Claude,
        Some("sample-role"),
        Some("sample-role"),
        Some("old-version"),
        None,
        None,
        WorkTypeDeliveryStatus::Ending
    )]
    #[case::unsupported_engine(
        Some("sample-role"),
        true,
        Engine::Codex,
        None,
        None,
        None,
        None,
        None,
        WorkTypeDeliveryStatus::UnsupportedEngine
    )]
    #[case::error(
        Some("sample-role"),
        true,
        Engine::Claude,
        Some("sample-role"),
        Some("sample-role"),
        None,
        None,
        Some("saved error"),
        WorkTypeDeliveryStatus::Error
    )]
    #[case::delivering(Some("sample-role"), true, Engine::Claude, Some("sample-role"), Some("sample-role"), Some("old-version"), Some((1, 3)), None, WorkTypeDeliveryStatus::Delivering)]
    #[case::pending_version(
        Some("sample-role"),
        true,
        Engine::Claude,
        Some("sample-role"),
        Some("sample-role"),
        Some("old-version"),
        None,
        None,
        WorkTypeDeliveryStatus::Pending
    )]
    #[case::pending_context_role(
        Some("sample-role"),
        true,
        Engine::Claude,
        Some("sample-role"),
        Some("previous-role"),
        Some("old-version"),
        None,
        None,
        WorkTypeDeliveryStatus::Pending
    )]
    #[case::pending_role_switch(
        Some("sample-role"),
        true,
        Engine::Claude,
        Some("previous-role"),
        Some("previous-role"),
        Some("old-version"),
        None,
        None,
        WorkTypeDeliveryStatus::Pending
    )]
    #[case::pending_role_switch_with_old_delivery(
        Some("sample-role"),
        true,
        Engine::Claude,
        Some("previous-role"),
        Some("previous-role"),
        Some("old-version"),
        Some((1, 3)),
        None,
        WorkTypeDeliveryStatus::Pending
    )]
    fn reports_derived_status(
        #[case] work_type_name: Option<&str>,
        #[case] persistent: bool,
        #[case] engine: Engine,
        #[case] state_skill_name: Option<&str>,
        #[case] context_skill_name: Option<&str>,
        #[case] version_in_context: Option<&str>,
        #[case] delivery_progress: Option<(usize, usize)>,
        #[case] last_error: Option<&str>,
        #[case] expected: WorkTypeDeliveryStatus,
        role_skill_dir: TempDir,
    ) {
        let mut target = session("sample-session");
        target.work_type = work_type_name.map(str::to_owned);
        target.engine = engine;
        target.persistent_skill = state_skill_name.map(|skill_name| PersistentSkillState {
            skill_name: skill_name.to_owned(),
            skill_path: None,
            version_in_context: version_in_context.map(str::to_owned),
            context_skill_name: context_skill_name.map(str::to_owned),
            injected_at: None,
            delivery: delivery_progress.map(|(next_part, parts)| PersistentSkillDelivery {
                version: "pending-version".to_owned(),
                budget: 100,
                next_part,
                parts,
            }),
            last_error: last_error.map(str::to_owned),
        });
        let mut work_types = HashMap::new();
        if let Some(name) = work_type_name {
            work_types.insert(name.to_owned(), work_type(persistent));
        }
        let status = build_status(&target, &work_types, Some(role_skill_dir.path()), None);

        assert_eq!(status.status, expected);
    }

    #[rstest]
    fn reports_resolution_error_when_switching_persistent_roles(role_skill_dir: TempDir) {
        let mut target = session("sample-session");
        target.work_type = Some("sample-role".to_owned());
        target.work_type_pinned = true;
        target.persistent_skill = Some(PersistentSkillState {
            skill_name: "previous-role".to_owned(),
            skill_path: Some(PathBuf::from("/fixture/previous-role/SKILL.md")),
            version_in_context: Some("old-version".to_owned()),
            context_skill_name: Some("previous-role".to_owned()),
            injected_at: None,
            delivery: None,
            last_error: None,
        });
        let work_types = HashMap::from([("sample-role".to_owned(), work_type(true))]);
        let missing_config_dir = role_skill_dir.path().join("missing-config");
        let status = build_status(&target, &work_types, Some(&missing_config_dir), None);
        let skill_path = missing_config_dir.join("skills/sample-role/SKILL.md");

        assert_eq!(
            status,
            WorkTypeStatus {
                session_id: "sample-session".to_owned(),
                engine: Engine::Claude,
                work_type: Some("sample-role".to_owned()),
                pinned: true,
                persistent: Some(true),
                current_skill_path: None,
                current_skill_version: None,
                version_in_context: Some("old-version".to_owned()),
                context_skill_name: Some("previous-role".to_owned()),
                injected_at: None,
                delivery_next_part: None,
                delivery_parts: None,
                error: Some(format!(
                    "persistent skill `sample-role` was not found; searched paths:\n  - {}",
                    skill_path.display()
                )),
                status: WorkTypeDeliveryStatus::Error,
            },
        );
    }

    #[rstest]
    fn reports_applied_when_the_recorded_role_and_version_match(role_skill_dir: TempDir) {
        let mut target = session("sample-session");
        target.work_type = Some("sample-role".to_owned());
        let work_types = HashMap::from([("sample-role".to_owned(), work_type(true))]);
        let resolved = build_status(&target, &work_types, Some(role_skill_dir.path()), None);
        target.persistent_skill = Some(PersistentSkillState {
            skill_name: "sample-role".to_owned(),
            skill_path: resolved.current_skill_path.map(PathBuf::from),
            version_in_context: resolved.current_skill_version,
            context_skill_name: Some("sample-role".to_owned()),
            injected_at: None,
            delivery: None,
            last_error: None,
        });

        let status = build_status(&target, &work_types, Some(role_skill_dir.path()), None);

        assert_eq!(status.status, WorkTypeDeliveryStatus::Applied);
    }

    #[rstest]
    fn reports_the_next_pending_part_number(role_skill_dir: TempDir) {
        let mut target = session("sample-session");
        target.work_type = Some("sample-role".to_owned());
        target.persistent_skill = Some(PersistentSkillState {
            skill_name: "sample-role".to_owned(),
            skill_path: None,
            version_in_context: None,
            context_skill_name: None,
            injected_at: None,
            delivery: Some(PersistentSkillDelivery {
                version: "pending-version".to_owned(),
                budget: 100,
                next_part: 1,
                parts: 3,
            }),
            last_error: None,
        });
        let work_types = HashMap::from([("sample-role".to_owned(), work_type(true))]);
        let status = build_status(&target, &work_types, Some(role_skill_dir.path()), None);

        assert_eq!(
            (
                status.delivery_next_part,
                status.delivery_parts,
                status.status,
            ),
            (Some(2), Some(3), WorkTypeDeliveryStatus::Delivering,),
        );
    }

    #[rstest]
    fn reports_skill_resolution_error_in_the_complete_status(role_skill_dir: TempDir) {
        let mut target = session("sample-session");
        target.work_type = Some("sample-role".to_owned());
        let work_types = HashMap::from([("sample-role".to_owned(), work_type(true))]);
        let missing_config_dir = role_skill_dir.path().join("missing-config");
        let status = build_status(&target, &work_types, Some(&missing_config_dir), None);
        let skill_path = missing_config_dir.join("skills/sample-role/SKILL.md");
        let error = format!(
            "persistent skill `sample-role` was not found; searched paths:\n  - {}",
            skill_path.display()
        );

        assert_eq!(
            status,
            WorkTypeStatus {
                session_id: "sample-session".to_owned(),
                engine: Engine::Claude,
                work_type: Some("sample-role".to_owned()),
                pinned: false,
                persistent: Some(true),
                current_skill_path: None,
                current_skill_version: None,
                version_in_context: None,
                context_skill_name: None,
                injected_at: None,
                delivery_next_part: None,
                delivery_parts: None,
                error: Some(error),
                status: WorkTypeDeliveryStatus::Error,
            },
        );
    }

    #[test]
    fn serializes_the_complete_json_shape() {
        let mut target = session("sample-session");
        target.work_type = Some("other-role".to_owned());
        target.work_type_pinned = true;
        let status = build_status(&target, &config().agent.work_types, None, None);

        assert_eq!(
            serde_json::to_value(status).expect("status should serialize"),
            serde_json::json!({
                "session_id": "sample-session",
                "engine": "claude",
                "work_type": "other-role",
                "pinned": true,
                "persistent": false,
                "current_skill_path": null,
                "current_skill_version": null,
                "version_in_context": null,
                "context_skill_name": null,
                "injected_at": null,
                "delivery_next_part": null,
                "delivery_parts": null,
                "error": null,
                "status": "not_persistent"
            }),
        );
    }

    #[rstest]
    fn reports_a_changed_version_after_the_skill_file_changes(role_skill_dir: TempDir) {
        let skill_path = role_skill_dir.path().join("skills/sample-role/SKILL.md");
        let mut target = session("sample-session");
        target.work_type = Some("sample-role".to_owned());
        let work_types = HashMap::from([("sample-role".to_owned(), work_type(true))]);
        let previous = build_status(&target, &work_types, Some(role_skill_dir.path()), None);
        std::fs::write(
            &skill_path,
            indoc! {"
                ---
                name: sample-role
                ---
                Revised fictional role definition.
            "},
        )
        .expect("updated skill file should be written");
        let current = build_status(&target, &work_types, Some(role_skill_dir.path()), None);

        assert_eq!(
            (
                previous.current_skill_version == current.current_skill_version,
                current.current_skill_path,
                current.status,
            ),
            (
                false,
                Some(skill_path.to_string_lossy().into_owned()),
                WorkTypeDeliveryStatus::Pending,
            ),
        );
    }
}
