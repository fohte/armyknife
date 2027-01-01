use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Result, bail};
use chrono::Utc;

use crate::commands::agent::session_pr_context::Capture;
use crate::commands::agent::store;
use crate::commands::agent::types::{
    ChildLaunchPermission, Engine, Session, SessionPrContext, SessionStatus, TmuxInfo,
};
use crate::infra::tmux;
use crate::infra::tmux::layout::AgentLaunchRoute;
use crate::shared::env_var::{EnvVars, parse_ancestor_session_ids};

pub(super) fn record_codex_daemon_metadata(
    route: &AgentLaunchRoute,
    cwd: &str,
    env_vars: &[(&str, &str)],
) {
    let Some(thread_id) = route.codex_thread_id() else {
        return;
    };

    if let Err(error) = record_from_env(thread_id, Path::new(cwd), env_vars) {
        eprintln!(
            "[armyknife] warning: failed to save session metadata for Codex session {thread_id}: {error}"
        );
    }
}

/// Saves a Codex session before its first turn, so that the vibe mode its launch grants is on for
/// that turn. Fails rather than let the turn start with vibe mode off.
pub(super) fn record_codex_vibe_session(
    session_id: &str,
    pane_id: &str,
    cwd: &Path,
    env_vars: &[(&str, &str)],
) -> Result<()> {
    // Without a recorded pane, watch-web cannot act on a session that has no first turn yet.
    let tmux_info = tmux::get_pane_info_by_pane_id(pane_id)
        .map(|pane| -> Result<TmuxInfo> {
            Ok(TmuxInfo {
                session_name: pane.session_name,
                window_name: pane.window_name,
                window_index: pane.window_index,
                pane_id: pane.pane_id,
                socket_path: tmux::current_socket_path()?,
            })
        })
        .transpose()?;
    record_codex_vibe_session_in(
        &store::sessions_dir()?,
        session_id,
        cwd,
        env_vars,
        Some(super::super::session_pr_context::capture),
        tmux_info,
    )
}

fn record_codex_vibe_session_in(
    sessions_dir: &Path,
    session_id: &str,
    cwd: &Path,
    env_vars: &[(&str, &str)],
    capture_pr_context: Option<Capture>,
    tmux_info: Option<TmuxInfo>,
) -> Result<()> {
    let pr_context = capture_pr_context.and_then(|capture| capture(cwd));
    // The launch prompt stays unclaimed until the turn starts, so a failed launch can remove it.
    record_in(
        sessions_dir,
        session_id,
        cwd,
        pr_context,
        metadata_from_env(env_vars),
    )?;
    let session_lock = store::lock_session_for_update(sessions_dir, session_id)?;
    let session = session_lock.load()?.filter(|session| session.vibe_enabled);
    let Some(mut session) = session else {
        bail!("failed to turn on vibe mode for Codex session {session_id}");
    };
    if tmux_info.is_some() {
        session.tmux_info = tmux_info;
        session_lock.save(&session)?;
    }
    Ok(())
}

pub(super) fn discard_codex_session(session_id: &str) -> Result<()> {
    store::delete_session_from(&store::sessions_dir()?, session_id)?;
    Ok(())
}

fn record_from_env(session_id: &str, cwd: &Path, env_vars: &[(&str, &str)]) -> Result<()> {
    let sessions_dir = store::sessions_dir()?;
    record_from_env_in(
        &sessions_dir,
        session_id,
        cwd,
        env_vars,
        Some(super::super::session_pr_context::capture),
    )
}

fn record_from_env_in(
    sessions_dir: &Path,
    session_id: &str,
    cwd: &Path,
    env_vars: &[(&str, &str)],
    capture_pr_context: Option<Capture>,
) -> Result<()> {
    let metadata = metadata_from_env(env_vars);
    if metadata.label.is_none()
        && metadata.work_type.is_none()
        && metadata.child_launch.is_none()
        && !metadata.launched_with_vibe
        && metadata.ancestor_session_ids.is_empty()
        && metadata.launch_id.is_none()
        && metadata.has_initial_prompt.is_none()
    {
        return Ok(());
    }

    let pr_context = capture_pr_context.and_then(|capture| capture(cwd));
    let launch_id = metadata.launch_id;
    record_in(sessions_dir, session_id, cwd, pr_context, metadata)?;
    if let Some(launch_id) = launch_id
        && let Err(error) =
            store::claim_watch_web_launch_prompt_from(sessions_dir, launch_id, session_id)
    {
        tracing::warn!(
            event = "agent.new.watch_web_launch_prompt_claim_failed",
            session = session_id,
            launch_id,
            error = %error,
        );
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct SessionMetadata<'a> {
    label: Option<&'a str>,
    work_type: Option<&'a str>,
    child_launch: Option<ChildLaunchPermission>,
    launched_with_vibe: bool,
    ancestor_session_ids: Vec<String>,
    launch_id: Option<&'a str>,
    has_initial_prompt: Option<bool>,
}

fn non_empty_env<'a>(env_vars: &[(&str, &'a str)], name: &str) -> Option<&'a str> {
    env_vars
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, value)| *value)
        .filter(|value| !value.is_empty())
}

fn metadata_from_env<'a>(env_vars: &[(&str, &'a str)]) -> SessionMetadata<'a> {
    let child_launch_env = non_empty_env(env_vars, EnvVars::session_child_launch_name());
    let child_launch = child_launch_env.map(|value| ChildLaunchPermission::from_env(Some(value)));

    SessionMetadata {
        label: non_empty_env(env_vars, EnvVars::session_label_name()),
        work_type: non_empty_env(env_vars, EnvVars::session_work_type_name()),
        child_launch,
        launched_with_vibe: non_empty_env(env_vars, EnvVars::session_vibe_launch_name()).is_some(),
        ancestor_session_ids: non_empty_env(env_vars, EnvVars::ancestor_session_ids_name())
            .map(parse_ancestor_session_ids)
            .unwrap_or_default(),
        launch_id: non_empty_env(env_vars, EnvVars::session_launch_id_name()),
        has_initial_prompt: non_empty_env(env_vars, EnvVars::session_has_initial_prompt_name())
            .map(|value| value == "1"),
    }
}

fn record_in(
    sessions_dir: &Path,
    session_id: &str,
    cwd: &Path,
    pr_context: Option<SessionPrContext>,
    metadata: SessionMetadata<'_>,
) -> Result<()> {
    let session_lock = store::lock_session_for_update(sessions_dir, session_id)?;
    let now = Utc::now();
    let initial_status = if metadata.launch_id.is_some() {
        SessionStatus::initial_watch_web_launch(metadata.has_initial_prompt)
    } else {
        SessionStatus::Running
    };
    let mut session = session_lock.load()?.unwrap_or_else(|| Session {
        launch_id: None,
        archived_at: None,
        pr_context,
        created_pr_urls: Vec::new(),
        session_id: session_id.to_string(),
        work_type: None,
        child_launch: ChildLaunchPermission::Allow,
        work_type_pinned: false,
        vibe_enabled: false,
        launched_with_vibe: false,
        crit_urls: Vec::new(),
        crit_not_waiting_urls: Default::default(),
        web_uis: Vec::new(),
        pending_human_review_ids: Default::default(),
        cwd: cwd.to_path_buf(),
        transcript_path: None,
        tty: None,
        tmux_info: None,
        status: initial_status,
        created_at: now,
        updated_at: now,
        last_prompted_at: None,
        last_message: None,
        current_tool: None,
        current_tool_name: None,
        label: None,
        ancestor_session_ids: Vec::new(),
        pending_bg_task_ids: BTreeSet::new(),
        pending_agent_task_ids: BTreeSet::new(),
        pending_permission_agent_ids: BTreeSet::new(),
        status_after_permission: None,
        pending_permission_request_ids: Default::default(),
        read_at: (initial_status == SessionStatus::Stopped).then_some(now),
        sweep_signaled: false,
        stop_blocked_by_armyknife: false,
        prompt_id: None,
        agent_status: None,
        agent_status_clear_pending: false,
        engine: Engine::Codex,
        model: None,
        effort: None,
        persistent_skill: None,
    });

    if let Some(label) = metadata.label {
        session.label = Some(label.to_string());
    }
    // An explicit kind must win if a hook persisted a detected skill first.
    if let Some(work_type) = metadata.work_type {
        session.work_type = Some(work_type.to_string());
        session.work_type_pinned = true;
    }
    if let Some(child_launch) = metadata.child_launch {
        session.child_launch = child_launch;
    }
    session.launched_with_vibe |= metadata.launched_with_vibe;
    if !metadata.ancestor_session_ids.is_empty() {
        session.ancestor_session_ids = metadata.ancestor_session_ids;
    }
    if let Some(launch_id) = metadata.launch_id {
        session.launch_id = Some(launch_id.to_string());
    }
    // A human-prompted watch-web session must remain visible in Recent when its first prompt is filtered as peer traffic.
    if metadata.launch_id.is_some()
        && metadata.has_initial_prompt == Some(true)
        && session.last_prompted_at.is_none()
    {
        session.last_prompted_at = Some(now);
    }

    session_lock.apply_pending_launch_vibe(&mut session)?;
    session_lock.save(&session)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::session_pr_context::fixed_context_capture;
    use chrono::{TimeZone, Utc};
    use rstest::{fixture, rstest};
    use serde_json::{Value, json};
    use std::path::PathBuf;
    use tempfile::TempDir;

    #[fixture]
    fn sessions_dir() -> TempDir {
        TempDir::new().expect("temp dir creation should succeed")
    }

    fn existing_session() -> Session {
        let timestamp = Utc
            .with_ymd_and_hms(2026, 1, 2, 3, 4, 5)
            .single()
            .expect("timestamp should be valid");
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: "thread-a".to_string(),
            work_type: Some("detected-skill".to_string()),
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: ChildLaunchPermission::Allow,
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/workspace/original"),
            transcript_path: Some(PathBuf::from("/tmp/transcript.jsonl")),
            tty: Some("/dev/ttys001".to_string()),
            tmux_info: None,
            status: SessionStatus::Stopped,
            created_at: timestamp,
            updated_at: timestamp,
            last_prompted_at: None,
            last_message: Some("done".to_string()),
            current_tool: None,
            current_tool_name: None,
            label: Some("generated label".to_string()),
            ancestor_session_ids: vec!["existing-parent".to_string()],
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
            engine: Engine::Codex,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    fn session_json(sessions_dir: &Path) -> Value {
        let session = store::load_session_from(sessions_dir, "thread-a")
            .expect("load should succeed")
            .expect("session should exist");
        serde_json::to_value(session).expect("session should serialize")
    }

    fn normalized_session_json(sessions_dir: &Path) -> Value {
        let mut session = session_json(sessions_dir);
        for field in ["created_at", "updated_at", "last_prompted_at", "read_at"] {
            if session.get(field).is_some_and(|value| !value.is_null()) {
                session[field] = json!("<timestamp>");
            }
        }
        session
    }

    #[rstest]
    #[case::without_initial_prompt("0", "stopped")]
    #[case::with_initial_prompt("1", "running")]
    fn records_watch_web_launch_status_from_the_launch_environment(
        sessions_dir: TempDir,
        #[case] has_initial_prompt: &str,
        #[case] expected_status: &str,
    ) {
        let env_vars = [
            (EnvVars::session_launch_id_name(), "launch-fixture"),
            (
                EnvVars::session_has_initial_prompt_name(),
                has_initial_prompt,
            ),
        ];

        record_from_env_in(
            sessions_dir.path(),
            "thread-a",
            Path::new("/workspace/project"),
            &env_vars,
            None,
        )
        .unwrap();

        let actual = normalized_session_json(sessions_dir.path());
        let mut expected = json!({
            "session_id": "thread-a",
            "launch_id": "launch-fixture",
            "cwd": "/workspace/project",
            "transcript_path": null,
            "tty": null,
            "tmux_info": null,
            "status": expected_status,
            "created_at": "<timestamp>",
            "updated_at": "<timestamp>",
            "last_message": null,
            "current_tool": null,
            "label": null,
            "work_type": null,
            "ancestor_session_ids": [],
            "pending_bg_task_ids": [],
            "pending_agent_task_ids": [],
            "pending_permission_agent_ids": [],
            "read_at": null,
            "sweep_signaled": false,
            "engine": "codex"
        });
        if has_initial_prompt == "1" {
            expected["last_prompted_at"] = json!("<timestamp>");
        } else {
            expected["read_at"] = json!("<timestamp>");
        }
        assert_eq!(actual, expected,);
    }

    #[test]
    fn codex_metadata_claims_the_initial_prompt_for_its_launch_id() {
        let sessions_dir = tempfile::tempdir().expect("sessions directory should be created");
        let launch_id = "fixture-launch";
        let launch_session_id = store::watch_web_launch_session_id(launch_id);
        let sent_at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).single().unwrap();
        store::insert_watch_web_queued_prompt_from(
            sessions_dir.path(),
            &launch_session_id,
            &launch_session_id,
            "Inspect this image.",
            &[store::WatchWebQueuedAttachment::Image {
                source: "/api/images/fixture.png".to_string(),
                path: None,
            }],
            None,
            sent_at,
        )
        .expect("queued prompt should be inserted");
        let env_vars = [(EnvVars::session_launch_id_name(), launch_id)];

        record_from_env_in(
            sessions_dir.path(),
            "thread-a",
            Path::new("/fixture/project"),
            &env_vars,
            None,
        )
        .expect("Codex session metadata should be saved");

        assert_eq!(
            (
                store::watch_web_queued_prompts_from(sessions_dir.path(), &launch_session_id)
                    .expect("unclaimed prompts should load"),
                store::watch_web_queued_prompts_from(sessions_dir.path(), "thread-a")
                    .expect("claimed prompts should load"),
            ),
            (
                vec![],
                vec![store::WatchWebQueuedPrompt {
                    id: 1,
                    message_id: Some(launch_session_id),
                    content: "Inspect this image.".to_string(),
                    action_event_kind: None,
                    action_event_data: None,
                    attachments: vec![store::WatchWebQueuedAttachment::Image {
                        source: "/api/images/fixture.png".to_string(),
                        path: None,
                    }],
                    resolved: false,
                    receiver_pid: None,
                    sent_at,
                    hold: None,
                }],
            ),
        );
    }

    fn vibe_enabled(sessions_dir: &Path, session_id: &str) -> Option<bool> {
        store::load_session_from(sessions_dir, session_id)
            .expect("load should succeed")
            .map(|session| session.vibe_enabled)
    }

    #[rstest]
    #[case::granted(true, None, true)]
    #[case::not_granted(
        false,
        Some("failed to turn on vibe mode for Codex session thread-a"),
        false
    )]
    fn codex_vibe_session_is_recorded_before_its_turn(
        sessions_dir: TempDir,
        #[case] granted: bool,
        #[case] expected_error: Option<&str>,
        #[case] expected_vibe: bool,
    ) {
        if granted {
            store::grant_pending_launch_vibe(sessions_dir.path(), "launch-fixture").unwrap();
        }
        let launch_session_id = store::watch_web_launch_session_id("launch-fixture");
        store::insert_watch_web_queued_prompt_from(
            sessions_dir.path(),
            &launch_session_id,
            &launch_session_id,
            "Inspect the fixture.",
            &[],
            None,
            Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).single().unwrap(),
        )
        .unwrap();
        let env_vars = [(EnvVars::session_launch_id_name(), "launch-fixture")];
        let tmux_info = TmuxInfo {
            session_name: "main".to_string(),
            window_name: "codex".to_string(),
            window_index: 1,
            pane_id: "%42".to_string(),
            socket_path: Some("test-socket".to_string()),
        };

        let result = record_codex_vibe_session_in(
            sessions_dir.path(),
            "thread-a",
            Path::new("/workspace/project"),
            &env_vars,
            None,
            Some(tmux_info.clone()),
        );

        let session = store::load_session_from(sessions_dir.path(), "thread-a")
            .expect("load should succeed")
            .expect("session should exist");
        let prompt_counts = [launch_session_id.as_str(), "thread-a"].map(|id| {
            store::watch_web_queued_prompts_from(sessions_dir.path(), id)
                .expect("prompts should load")
                .len()
        });
        assert_eq!(
            (
                result.err().map(|error| error.to_string()),
                session.vibe_enabled,
                session.tmux_info,
                prompt_counts,
            ),
            (
                expected_error.map(str::to_string),
                expected_vibe,
                expected_vibe.then_some(tmux_info),
                [1, 0],
            ),
        );
    }

    #[rstest]
    fn a_launch_grant_turns_on_vibe_mode_for_one_session(sessions_dir: TempDir) {
        store::grant_pending_launch_vibe(sessions_dir.path(), "launch-fixture").unwrap();
        let env_vars = [(EnvVars::session_launch_id_name(), "launch-fixture")];

        // The first session is recorded twice, as a Codex vibe launch does.
        for session_id in ["thread-a", "thread-a", "thread-b"] {
            record_from_env_in(
                sessions_dir.path(),
                session_id,
                Path::new("/workspace/project"),
                &env_vars,
                None,
            )
            .unwrap();
        }

        assert_eq!(
            ["thread-a", "thread-b"].map(|id| vibe_enabled(sessions_dir.path(), id)),
            [Some(true), Some(false)],
        );
    }

    #[rstest]
    #[case::with_work_type(Some("sample-skill"), Some("sample-skill"), true)]
    #[case::without_work_type(None, None, false)]
    fn creates_session_before_hook_runs(
        sessions_dir: TempDir,
        #[case] work_type: Option<&str>,
        #[case] expected_work_type: Option<&str>,
        #[case] expected_work_type_pinned: bool,
    ) {
        record_in(
            sessions_dir.path(),
            "thread-a",
            Path::new("/workspace/delegate"),
            Some(SessionPrContext {
                owner: "sample-owner".to_string(),
                repo: "sample-repo".to_string(),
                branch: "sample-branch".to_string(),
                worktree_path: None,
                checklist_item_id: Some("sample-item".to_string()),
            }),
            SessionMetadata {
                label: Some("explicit label"),
                launch_id: None,
                has_initial_prompt: None,
                work_type,
                child_launch: None,
                launched_with_vibe: false,
                ancestor_session_ids: vec!["root".to_string(), "parent".to_string()],
            },
        )
        .expect("record should succeed");

        let mut actual = session_json(sessions_dir.path());
        actual["created_at"] = json!("<timestamp>");
        actual["updated_at"] = json!("<timestamp>");
        let mut expected = json!({
            "session_id": "thread-a",
            "pr_context": {
                "owner": "sample-owner",
                "repo": "sample-repo",
                "branch": "sample-branch",
                "checklist_item_id": "sample-item"
            },
            "cwd": "/workspace/delegate",
            "transcript_path": null,
            "tty": null,
            "tmux_info": null,
            "status": "running",
            "created_at": "<timestamp>",
            "updated_at": "<timestamp>",
            "last_message": null,
            "current_tool": null,
            "label": "explicit label",
            "work_type": expected_work_type,
            "ancestor_session_ids": ["root", "parent"],
            "pending_bg_task_ids": [],
            "pending_agent_task_ids": [],
            "pending_permission_agent_ids": [],
            "read_at": null,
            "sweep_signaled": false,
            "engine": "codex"
        });
        if expected_work_type_pinned {
            expected["work_type_pinned"] = json!(true);
        }
        assert_eq!(actual, expected);
    }

    #[rstest]
    #[case::kind_only(EnvVars::session_work_type_name(), "sample-skill")]
    #[case::child_launch_allowed(EnvVars::session_child_launch_name(), "allow")]
    #[case::child_launch_denied(EnvVars::session_child_launch_name(), "deny")]
    #[case::vibe_launch_only(EnvVars::session_vibe_launch_name(), "1")]
    fn records_single_launch_metadata(
        sessions_dir: TempDir,
        #[case] key: &str,
        #[case] value: &str,
    ) {
        let env_vars = [(key, value)];
        record_from_env_in(
            sessions_dir.path(),
            "thread-a",
            Path::new("/workspace/delegate"),
            &env_vars,
            Some(fixed_context_capture),
        )
        .expect("record should succeed");

        let mut actual = session_json(sessions_dir.path());
        actual["created_at"] = json!("<timestamp>");
        actual["updated_at"] = json!("<timestamp>");
        let mut expected = json!({
            "session_id": "thread-a",
            "pr_context": {
                "owner": "sample-owner",
                "repo": "sample-repo",
                "branch": "sample-branch",
                "worktree_path": "/workspace/sample-worktree",
                "checklist_item_id": "sample-item"
            },
            "cwd": "/workspace/delegate",
            "transcript_path": null,
            "tty": null,
            "tmux_info": null,
            "status": "running",
            "created_at": "<timestamp>",
            "updated_at": "<timestamp>",
            "last_message": null,
            "current_tool": null,
            "label": null,
            "work_type": null,
            "ancestor_session_ids": [],
            "pending_bg_task_ids": [],
            "pending_agent_task_ids": [],
            "pending_permission_agent_ids": [],
            "read_at": null,
            "sweep_signaled": false,
            "engine": "codex"
        });
        if key == EnvVars::session_work_type_name() {
            expected["work_type"] = json!(value);
            expected["work_type_pinned"] = json!(true);
        } else if key == EnvVars::session_child_launch_name() {
            if value == "deny" {
                expected["child_launch"] = json!("deny");
            }
        } else {
            expected["launched_with_vibe"] = json!(true);
        }
        assert_eq!(actual, expected);
    }

    #[rstest]
    #[case::explicit_metadata_overrides_detected_kind(
        Some("explicit label"),
        Some("sample-skill"),
        &["new-parent"],
        Some("explicit label"),
        Some("sample-skill"),
        &["new-parent"]
    )]
    #[case::omitted_metadata_preserves_existing(
        None,
        None,
        &["new-parent"],
        Some("generated label"),
        Some("detected-skill"),
        &["new-parent"]
    )]
    #[case::empty_ancestors_preserve_ancestor_chain(
        Some("explicit label"),
        Some("sample-skill"),
        &[],
        Some("explicit label"),
        Some("sample-skill"),
        &["existing-parent"]
    )]
    fn updates_metadata_after_hook_runs(
        sessions_dir: TempDir,
        #[case] label: Option<&str>,
        #[case] work_type: Option<&str>,
        #[case] ancestors: &[&str],
        #[case] expected_label: Option<&str>,
        #[case] expected_work_type: Option<&str>,
        #[case] expected_ancestors: &[&str],
    ) {
        let existing = existing_session();
        store::save_session_to(sessions_dir.path(), &existing).expect("save should succeed");
        let ancestors = ancestors
            .iter()
            .map(|id| (*id).to_string())
            .collect::<Vec<_>>();

        record_in(
            sessions_dir.path(),
            "thread-a",
            Path::new("/workspace/delegate"),
            None,
            SessionMetadata {
                label,
                launch_id: None,
                has_initial_prompt: None,
                work_type,
                child_launch: None,
                launched_with_vibe: false,
                ancestor_session_ids: ancestors,
            },
        )
        .expect("record should succeed");

        let mut expected = serde_json::to_value(existing).expect("session should serialize");
        expected["label"] = json!(expected_label);
        expected["work_type"] = json!(expected_work_type);
        expected["ancestor_session_ids"] = json!(expected_ancestors);
        if work_type.is_some() {
            expected["work_type_pinned"] = json!(true);
        }
        assert_eq!(session_json(sessions_dir.path()), expected);
    }

    #[rstest]
    fn preserves_prompt_timestamp_when_recording_watch_web_launch_metadata(sessions_dir: TempDir) {
        let mut existing = existing_session();
        existing.last_prompted_at = Some(existing.created_at);
        store::save_session_to(sessions_dir.path(), &existing).expect("save should succeed");

        record_in(
            sessions_dir.path(),
            "thread-a",
            Path::new("/workspace/project"),
            None,
            SessionMetadata {
                label: None,
                launch_id: Some("launch-fixture"),
                has_initial_prompt: Some(true),
                work_type: None,
                child_launch: None,
                launched_with_vibe: false,
                ancestor_session_ids: Vec::new(),
            },
        )
        .expect("record should succeed");

        existing.launch_id = Some("launch-fixture".to_string());
        assert_eq!(
            session_json(sessions_dir.path()),
            serde_json::to_value(existing).expect("session should serialize"),
        );
    }

    #[rstest]
    fn metadata_survives_later_hook_style_update(sessions_dir: TempDir) {
        record_in(
            sessions_dir.path(),
            "thread-a",
            Path::new("/workspace/delegate"),
            None,
            SessionMetadata {
                label: None,
                launch_id: None,
                has_initial_prompt: None,
                work_type: None,
                child_launch: None,
                launched_with_vibe: true,
                ancestor_session_ids: vec!["parent".to_string()],
            },
        )
        .expect("record should succeed");
        let mut expected = session_json(sessions_dir.path());
        expected["status"] = json!("stopped");

        let session_lock = store::lock_session_for_update(sessions_dir.path(), "thread-a")
            .expect("lock should succeed");
        let mut session = session_lock
            .load()
            .expect("load should succeed")
            .expect("session should exist");
        session.status = SessionStatus::Stopped;
        session_lock.save(&session).expect("save should succeed");
        drop(session_lock);

        let actual = session_json(sessions_dir.path());
        assert_eq!(actual, expected);
    }

    #[rstest]
    #[case::trims_ids(" root, parent ", &["root", "parent"])]
    #[case::empty_value("", &[])]
    fn parses_ancestor_session_ids(#[case] input: &str, #[case] expected: &[&str]) {
        assert_eq!(parse_ancestor_session_ids(input), expected);
    }

    #[rstest]
    fn extracts_child_launch_metadata_from_env() {
        let env_vars = [
            ("UNRELATED", "value"),
            (EnvVars::session_launch_id_name(), "launch-fixture"),
            (EnvVars::session_has_initial_prompt_name(), "1"),
            (EnvVars::session_label_name(), "delegate label"),
            (EnvVars::session_work_type_name(), "sample-skill"),
            (EnvVars::session_child_launch_name(), "deny"),
            (EnvVars::session_vibe_launch_name(), "1"),
            (EnvVars::ancestor_session_ids_name(), "root, parent"),
        ];

        assert_eq!(
            metadata_from_env(&env_vars),
            SessionMetadata {
                label: Some("delegate label"),
                launch_id: Some("launch-fixture"),
                has_initial_prompt: Some(true),
                work_type: Some("sample-skill"),
                child_launch: Some(ChildLaunchPermission::Deny),
                launched_with_vibe: true,
                ancestor_session_ids: vec!["root".to_string(), "parent".to_string()],
            }
        );
    }
}
