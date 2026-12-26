//! Tmux-resurrect integration for Claude Code session restoration.
//!
//! This module provides commands to save and restore Claude Code session IDs
//! when tmux-resurrect saves/restores tmux sessions. Since tmux user options
//! are not automatically preserved by tmux-resurrect, we need to explicitly
//! save them to a state file and restore them after tmux-resurrect completes.

use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;
use clap::{Args, Subcommand};

use super::store;
use super::types::{Engine, Session, TMUX_SESSION_OPTION, TMUX_SESSION_OPTION_LEGACY};
use crate::infra::tmux;
use crate::shared::log::short_run_id;

mod restore;
mod state_file;
use state_file::{
    RestoredPaneSession, SavedPaneSession, format_engine, read_previous_state_file,
    state_file_path, write_state_file,
};

pub(in crate::commands::agent) use state_file::RestoredPaneSession as PaneResumeSession;

#[derive(Subcommand, Clone, Debug, PartialEq, Eq)]
pub enum ResurrectCommands {
    /// Save all pane session IDs (called from tmux-resurrect post-save hook)
    Save(SaveArgs),

    /// Restore pane session IDs (called from tmux-resurrect post-restore hook)
    Restore(RestoreArgs),
}

#[derive(Args, Clone, Debug, PartialEq, Eq)]
pub struct SaveArgs {}

#[derive(Args, Clone, Debug, PartialEq, Eq)]
pub struct RestoreArgs {}

/// Runs the resurrect subcommand.
pub fn run(cmd: &ResurrectCommands) -> Result<()> {
    match cmd {
        ResurrectCommands::Save(args) => run_save(args),
        ResurrectCommands::Restore(args) => run_restore(args),
    }
}

/// Saves all pane session IDs to the state file.
///
/// Format: session_name:window_index.pane_index<TAB>session_id<TAB>ancestor_session_ids<TAB>engine<TAB>launched_with_vibe<TAB>work_type
/// `work_type` is JSON-encoded to preserve tabs and newlines in the TSV row.
/// This format uses pane position (session:window.pane) rather than pane_id
/// because pane_id changes after tmux-resurrect restore.
/// Session metadata comes from the store when available, with the previous
/// state file as a fallback because a tmux server restart can wipe the store
/// before restore gets a chance to run.
fn run_save(_args: &SaveArgs) -> Result<()> {
    let run_id = short_run_id();
    let span = tracing::info_span!("agent.resurrect.save", run_id = %run_id);
    let _entered = span.enter();

    let panes = tmux::list_all_panes_with_option(TMUX_SESSION_OPTION, TMUX_SESSION_OPTION_LEGACY);
    let state_file = state_file_path()?;
    let sessions_dir = store::sessions_dir()?;

    tracing::info!(
        event = "agent.resurrect.save.start",
        pane_count = panes.len()
    );

    // Preserve the existing state file when no panes carry a session ID.
    // The tmux server may simply have just restarted and not yet been restored,
    // and the state file is consumed by tmux-resurrect's post-restore hook.
    if panes.is_empty() {
        tracing::info!(
            event = "agent.resurrect.save.skip",
            reason = "no panes with session option"
        );
        return Ok(());
    }

    let previous_sessions: HashMap<_, _> = load_previous_sessions(&state_file)
        .into_values()
        .map(|session| (session.session_id.clone(), session))
        .collect();

    // Convert panes to the format expected by write_state_file
    let pane_sessions: Vec<_> = panes
        .into_iter()
        .filter_map(|pane| {
            let session_id = pane.option_value?;
            let metadata = load_session_metadata(&sessions_dir, &session_id, &previous_sessions);
            let Some(engine) = metadata.engine else {
                tracing::warn!(
                    event = "agent.resurrect.save.unknown_engine",
                    session = %session_id,
                );
                return None;
            };
            Some(SavedPaneSession {
                session_name: pane.session_name,
                window_index: pane.window_index,
                pane_index: pane.pane_index,
                session_id,
                ancestor_session_ids: metadata.ancestor_session_ids,
                engine,
                launched_with_vibe: metadata.launched_with_vibe,
                work_type: metadata.work_type,
            })
        })
        .collect();

    tracing::info!(
        event = "agent.resurrect.save.summary",
        saved = pane_sessions.len()
    );

    write_state_file(&state_file, &pane_sessions)
}

fn load_previous_sessions(state_file: &Path) -> HashMap<String, RestoredPaneSession> {
    match read_previous_state_file(state_file) {
        Ok(sessions) => sessions,
        Err(error) => {
            tracing::warn!(
                event = "agent.resurrect.save.previous_state_load_failed",
                path = %state_file.display(),
                %error,
            );
            HashMap::new()
        }
    }
}

fn load_session_metadata(
    sessions_dir: &Path,
    session_id: &str,
    previous_sessions: &HashMap<String, RestoredPaneSession>,
) -> RestoredPaneSession {
    let loaded = store::load_session_from(sessions_dir, session_id);
    session_metadata_from_load(session_id, loaded, previous_sessions)
}

fn session_metadata_from_load(
    session_id: &str,
    loaded: Result<Option<Session>>,
    previous_sessions: &HashMap<String, RestoredPaneSession>,
) -> RestoredPaneSession {
    match loaded {
        Ok(Some(session)) => RestoredPaneSession {
            session_id: session_id.to_string(),
            ancestor_session_ids: session.ancestor_session_ids,
            engine: Some(session.engine),
            launched_with_vibe: session.launched_with_vibe,
            work_type: session.work_type,
        },
        Ok(None) => unrecorded_session_metadata(session_id, previous_sessions),
        Err(error) => {
            tracing::warn!(
                event = "agent.resurrect.save.session_load_failed",
                session = %session_id,
                %error,
            );
            unrecorded_session_metadata(session_id, previous_sessions)
        }
    }
}

fn unrecorded_session_metadata(
    session_id: &str,
    previous_sessions: &HashMap<String, RestoredPaneSession>,
) -> RestoredPaneSession {
    let mut metadata = previous_sessions
        .get(session_id)
        .cloned()
        .unwrap_or_else(|| RestoredPaneSession {
            session_id: session_id.to_string(),
            ancestor_session_ids: Vec::new(),
            engine: None,
            launched_with_vibe: false,
            work_type: None,
        });
    // The state file can carry a wrongly guessed engine, so the ID wins.
    metadata.engine = Engine::from_session_id(session_id).or(metadata.engine);
    metadata
}

#[cfg(test)]
fn load_ancestor_session_ids(sessions_dir: &Path, session_id: &str) -> Vec<String> {
    load_session_metadata(sessions_dir, session_id, &HashMap::new()).ancestor_session_ids
}

#[cfg(test)]
fn load_launched_with_vibe(sessions_dir: &Path, session_id: &str) -> bool {
    load_session_metadata(sessions_dir, session_id, &HashMap::new()).launched_with_vibe
}

fn run_restore(args: &RestoreArgs) -> Result<()> {
    restore::run_restore(args)
}

/// Builds the resume command used when restarting an existing session.
pub(in crate::commands::agent) fn resume_command_for(
    pane_session: &RestoredPaneSession,
    engine: Engine,
    pane_has_agent: bool,
) -> Option<String> {
    if pane_has_agent {
        return None;
    }
    Some(build_resume_command(pane_session, engine))
}

pub(in crate::commands::agent) fn resume_command_for_session(session: &Session) -> String {
    let pane_session = RestoredPaneSession {
        session_id: session.session_id.clone(),
        ancestor_session_ids: session.ancestor_session_ids.clone(),
        engine: Some(session.engine),
        launched_with_vibe: session.launched_with_vibe,
        work_type: session.work_type.clone(),
    };
    build_resume_command(&pane_session, session.engine)
}

fn build_resume_command(pane_session: &RestoredPaneSession, engine: Engine) -> String {
    // Quoted because `send-keys` types into an interactive shell where
    // metacharacters (spaces, `;`, backticks) would otherwise be parsed.
    let quoted_id = shlex::try_quote(&pane_session.session_id)
        .map(|cow| cow.into_owned())
        .unwrap_or_else(|_| pane_session.session_id.clone());
    let mut command = format!(
        "a agent resume {quoted_id} --engine {}",
        format_engine(engine)
    );
    if !pane_session.ancestor_session_ids.is_empty() {
        let joined = pane_session.ancestor_session_ids.join(",");
        let quoted_ancestors = shlex::try_quote(&joined)
            .map(|cow| cow.into_owned())
            .unwrap_or_else(|_| joined);
        command.push_str(&format!(" --ancestor-session-ids {quoted_ancestors}"));
    }
    if pane_session.launched_with_vibe {
        command.push_str(" --launched-with-vibe");
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::store;
    use crate::commands::agent::types::{Engine, Session};
    use rstest::{fixture, rstest};
    use std::path::PathBuf;
    use tempfile::TempDir;

    #[fixture]
    fn previous_session_metadata() -> HashMap<String, RestoredPaneSession> {
        let previous = RestoredPaneSession {
            session_id: "session-id".to_string(),
            ancestor_session_ids: vec!["root-id".to_string()],
            engine: Some(Engine::Codex),
            launched_with_vibe: true,
            work_type: Some("debugging".to_string()),
        };
        HashMap::from([("session-id".to_string(), previous)])
    }

    #[rstest]
    #[case::store_read_error(Err(anyhow::anyhow!("store unavailable")))]
    #[case::missing_store_row(Ok(None))]
    fn session_metadata_uses_previous_state_when_store_values_are_unavailable(
        #[case] loaded: Result<Option<Session>>,
        previous_session_metadata: HashMap<String, RestoredPaneSession>,
    ) {
        assert_eq!(
            session_metadata_from_load("session-id", loaded, &previous_session_metadata),
            previous_session_metadata["session-id"].clone(),
        );
    }

    #[test]
    fn session_metadata_uses_store_values_when_the_row_exists() {
        let mut session: Session = serde_json::from_value(serde_json::json!({
            "session_id": "session-id",
            "cwd": "/fixture/worktree",
            "transcript_path": null,
            "tmux_info": null,
            "status": "running",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_message": null,
        }))
        .unwrap();
        session.ancestor_session_ids = vec!["db-root".to_string()];
        session.engine = Engine::Codex;
        session.launched_with_vibe = true;
        session.work_type = Some("db-work-type".to_string());
        let previous_sessions = HashMap::from([(
            "session-id".to_string(),
            RestoredPaneSession {
                session_id: "session-id".to_string(),
                ancestor_session_ids: vec!["old-root".to_string()],
                engine: Some(Engine::Claude),
                launched_with_vibe: false,
                work_type: Some("old-work-type".to_string()),
            },
        )]);

        assert_eq!(
            session_metadata_from_load("session-id", Ok(Some(session)), &previous_sessions),
            RestoredPaneSession {
                session_id: "session-id".to_string(),
                ancestor_session_ids: vec!["db-root".to_string()],
                engine: Some(Engine::Codex),
                launched_with_vibe: true,
                work_type: Some("db-work-type".to_string()),
            },
        );
    }

    #[rstest]
    #[case::codex_id("00000000-0000-7000-8000-000000000001", None, Some(Engine::Codex))]
    #[case::claude_id("00000000-0000-4000-8000-000000000001", None, Some(Engine::Claude))]
    #[case::unknown_id("session-id", None, None)]
    #[case::other_uuid_version("00000000-0000-1000-8000-000000000001", None, None)]
    #[case::codex_id_over_previous_state(
        "00000000-0000-7000-8000-000000000001",
        Some(Engine::Claude),
        Some(Engine::Codex)
    )]
    #[case::previous_state_for_unknown_id("session-id", Some(Engine::Codex), Some(Engine::Codex))]
    fn session_metadata_picks_the_engine_without_a_store_row(
        #[case] session_id: &str,
        #[case] previous_engine: Option<Engine>,
        #[case] expected: Option<Engine>,
    ) {
        let metadata = |engine| RestoredPaneSession {
            session_id: session_id.to_string(),
            ancestor_session_ids: Vec::new(),
            engine,
            launched_with_vibe: false,
            work_type: None,
        };
        let previous_sessions = previous_engine
            .map(|engine| (session_id.to_string(), metadata(Some(engine))))
            .into_iter()
            .collect();

        assert_eq!(
            session_metadata_from_load(session_id, Ok(None), &previous_sessions),
            metadata(expected),
        );
    }

    #[test]
    fn invalid_utf8_previous_state_does_not_block_saving() {
        let temp_dir = TempDir::new().expect("temp dir");
        let state_file = temp_dir.path().join("state.txt");
        std::fs::write(&state_file, [0xff]).expect("write invalid UTF-8 state");

        assert_eq!(load_previous_sessions(&state_file), HashMap::new());
    }

    fn restored_pane_session(
        session_id: &str,
        ancestor_session_ids: &[&str],
        launched_with_vibe: bool,
    ) -> RestoredPaneSession {
        RestoredPaneSession {
            session_id: session_id.to_string(),
            ancestor_session_ids: ancestor_session_ids
                .iter()
                .map(|id| (*id).to_string())
                .collect(),
            engine: None,
            launched_with_vibe,
            work_type: None,
        }
    }

    mod load_ancestor_session_ids_tests {
        use std::collections::BTreeSet;

        use chrono::Utc;

        use super::*;
        use crate::commands::agent::types::{Engine, Session, SessionStatus};

        fn session_with_ancestors(id: &str, ancestor_session_ids: Vec<String>) -> Session {
            Session {
                launch_id: None,
                archived_at: None,
                pr_context: None,
                created_pr_urls: Vec::new(),
                session_id: id.to_string(),
                work_type: None,
                work_type_pinned: false,
                vibe_enabled: false,
                launched_with_vibe: false,
                child_launch: Default::default(),
                crit_urls: Vec::new(),
                crit_not_waiting_urls: Default::default(),
                web_uis: Vec::new(),
                pending_human_review_ids: Default::default(),
                cwd: PathBuf::from("/tmp/test"),
                transcript_path: None,
                tty: None,
                tmux_info: None,
                status: SessionStatus::Running,
                created_at: Utc::now(),
                updated_at: Utc::now(),
                last_prompted_at: None,
                last_message: None,
                current_tool: None,
                current_tool_name: None,
                label: None,
                ancestor_session_ids,
                pending_bg_task_ids: BTreeSet::new(),
                pending_agent_task_ids: BTreeSet::new(),
                pending_permission_agent_ids: BTreeSet::new(),
                status_after_permission: None,
                pending_permission_request_ids: Default::default(),
                read_at: None,
                sweep_signaled: false,
                stop_blocked_by_armyknife: false,
                prompt_id: None,
                agent_status: None,
                agent_status_clear_pending: false,
                engine: Engine::Claude,
                model: None,
                effort: None,
                persistent_skill: None,
            }
        }

        #[test]
        fn returns_ancestors_recorded_on_the_session() {
            let sessions_dir = TempDir::new().expect("temp dir");
            let session = session_with_ancestors(
                "sess-1",
                vec!["root-1".to_string(), "parent-1".to_string()],
            );
            store::save_session_to(sessions_dir.path(), &session).expect("save session");

            assert_eq!(
                load_ancestor_session_ids(sessions_dir.path(), "sess-1"),
                vec!["root-1".to_string(), "parent-1".to_string()]
            );
        }

        #[test]
        fn returns_empty_for_missing_session() {
            let sessions_dir = TempDir::new().expect("temp dir");

            assert_eq!(
                load_ancestor_session_ids(sessions_dir.path(), "no-such-session"),
                Vec::<String>::new()
            );
        }

        #[test]
        fn returns_vibe_launch_marker_recorded_on_the_session() {
            let sessions_dir = TempDir::new().expect("temp dir");
            let mut session = session_with_ancestors("sess-1", Vec::new());
            session.launched_with_vibe = true;
            store::save_session_to(sessions_dir.path(), &session).expect("save session");

            let expected = true;
            assert_eq!(
                load_launched_with_vibe(sessions_dir.path(), "sess-1"),
                expected
            );
        }
    }

    #[rstest]
    #[case::pane_has_agent(
        restored_pane_session("fixture-session", &[], false),
        Engine::Claude,
        true,
        None
    )]
    #[case::pane_is_free_without_ancestors(
        restored_pane_session("fixture-session", &[], false),
        Engine::Claude,
        false,
        Some("a agent resume fixture-session --engine claude".to_string())
    )]
    #[case::pane_is_free_with_ancestors(
        restored_pane_session("fixture-session", &["fixture-root", "fixture-parent"], false),
        Engine::Claude,
        false,
        Some("a agent resume fixture-session --engine claude --ancestor-session-ids 'fixture-root,fixture-parent'".to_string())
    )]
    #[case::pane_is_free_for_codex(
        restored_pane_session("fixture-session", &[], false),
        Engine::Codex,
        false,
        Some("a agent resume fixture-session --engine codex".to_string())
    )]
    #[case::quotes_shell_metacharacters(
        restored_pane_session("fixture session; echo sentinel", &[], false),
        Engine::Claude,
        false,
        Some("a agent resume 'fixture session; echo sentinel' --engine claude".to_string())
    )]
    #[case::pane_is_free_for_vibe_session(
        restored_pane_session("fixture-session", &[], true),
        Engine::Claude,
        false,
        Some("a agent resume fixture-session --engine claude --launched-with-vibe".to_string())
    )]
    fn resume_command_for_cases(
        #[case] pane_session: RestoredPaneSession,
        #[case] engine: Engine,
        #[case] pane_has_agent: bool,
        #[case] expected: Option<String>,
    ) {
        assert_eq!(
            resume_command_for(&pane_session, engine, pane_has_agent),
            expected
        );
    }

    mod resume_command_for_session_tests {
        use super::*;

        #[test]
        fn preserves_engine_ancestry_and_vibe() {
            let mut session: Session = serde_json::from_value(serde_json::json!({
                "session_id": "fixture-session",
                "cwd": "/fixture/worktree",
                "transcript_path": null,
                "tmux_info": null,
                "status": "ended",
                "created_at": "2026-01-01T00:00:00Z",
                "updated_at": "2026-01-01T00:00:00Z",
                "last_message": null,
            }))
            .unwrap();
            session.engine = Engine::Codex;
            session.ancestor_session_ids =
                vec!["fixture-root".to_string(), "fixture-parent".to_string()];
            session.launched_with_vibe = true;

            assert_eq!(
                resume_command_for_session(&session),
                "a agent resume fixture-session --engine codex --ancestor-session-ids 'fixture-root,fixture-parent' --launched-with-vibe",
            );
        }
    }
}
