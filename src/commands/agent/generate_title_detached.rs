//! `a agent internal generate-title-detached` command.
//!
//! Non-interactive title generation designed to be spawned in the
//! background by `a agent watch` (see `tui::title_generate::spawn_detached_title_generation`).
//! The caller is responsible for detaching (`setsid`); this command never
//! reads stdin and never writes to stdout/stderr. There is no progress
//! reporting -- the TUI does not wait on or watch this process, it only
//! applies the eventual result directly to the session's `label`.

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Args;

use crate::commands::agent::{claude_sessions, store, window_status};
use crate::commands::name_branch::{Backend, detect_backend};

const TITLE_FIELD_NAME: &str = "title";
const TITLE_PATTERN: &str = r"^\S[^\r\n]{0,39}$";

/// Tracing target for events emitted by this subcommand.
const EVENT_TARGET: &str = "armyknife::commands::agent::generate_title";

#[derive(Args, Clone, PartialEq, Eq)]
pub struct GenerateTitleDetachedArgs {
    /// Session to write the generated title into.
    pub session_id: String,
    /// File containing the LLM prompt (may be multi-KB; avoids argv limits).
    #[arg(long, value_name = "FILE")]
    pub prompt_file: PathBuf,
    /// The session's `label` at the moment Ctrl+g was pressed. The
    /// generated title is applied only if the on-disk label still equals
    /// this snapshot -- protects a manual rename made while generation
    /// was in flight. Absence means the label was unset at request time.
    #[arg(long, value_name = "LABEL")]
    pub previous_label: Option<String>,
    /// Keep transcript titles from being hidden by automatic generation.
    #[arg(long, hide = true)]
    pub check_transcript_title: bool,
}

pub fn run(args: &GenerateTitleDetachedArgs) -> Result<()> {
    // All failures stay off the parent TTY: `agent watch` spawns this process
    // detached and the silent contract is documented at the top of this
    // module. Still logged so a stuck-forever title has a trail to debug.
    if let Err(e) = run_inner(args) {
        tracing::warn!(
            target: EVENT_TARGET,
            event = "agent.generate_title.err",
            session_id = %args.session_id,
            msg = format!("{e:#}"),
        );
    }
    Ok(())
}

fn run_inner(args: &GenerateTitleDetachedArgs) -> Result<()> {
    let backend = detect_backend();
    generate_and_apply(args, backend.as_ref())
}

/// Reads the prompt file, calls `backend.generate`, and -- on success --
/// writes the session's `label` via a compare-and-swap keyed on
/// `args.previous_label`, so a manual rename made while generation was
/// running is never clobbered. Pulled out of `run_inner` so tests can
/// inject a fake `Backend` instead of spawning a real `claude`/`opencode`
/// subprocess.
fn generate_and_apply(args: &GenerateTitleDetachedArgs, backend: &dyn Backend) -> Result<()> {
    let prompt = fs::read_to_string(&args.prompt_file)
        .with_context(|| format!("failed to read prompt file: {}", args.prompt_file.display()))?;
    // The prompt carries transcript excerpts (first user message, latest
    // assistant message) -- best-effort delete right after reading so it
    // doesn't linger in `/tmp` across repeated Ctrl+g presses.
    let _ = fs::remove_file(&args.prompt_file);

    if args.check_transcript_title && transcript_has_title(&args.session_id)? {
        tracing::info!(
            target: EVENT_TARGET,
            event = "agent.generate_title.stale",
            session_id = %args.session_id,
            reason = "transcript_title_exists",
        );
        return Ok(());
    }

    let title = backend
        .generate(&prompt, TITLE_FIELD_NAME, TITLE_PATTERN)
        .inspect_err(|e| {
            tracing::warn!(
                target: EVENT_TARGET,
                event = "agent.generate_title.backend_err",
                session_id = %args.session_id,
                msg = format!("{e:#}"),
            );
        })?;

    // Claude writes the transcript outside the session database, so recheck after generation.
    if args.check_transcript_title && transcript_has_title(&args.session_id)? {
        tracing::info!(
            target: EVENT_TARGET,
            event = "agent.generate_title.stale",
            session_id = %args.session_id,
            reason = "transcript_title_exists",
        );
        return Ok(());
    }

    let applied = store::update_session_label_if_unchanged(
        &args.session_id,
        args.previous_label.as_deref(),
        Some(title),
    )?;

    if !applied {
        tracing::info!(
            target: EVENT_TARGET,
            event = "agent.generate_title.stale",
            session_id = %args.session_id,
        );
        return Ok(());
    }

    tracing::info!(
        target: EVENT_TARGET,
        event = "agent.generate_title.applied",
        session_id = %args.session_id,
    );
    if let Ok(Some(session)) = store::load_session(&args.session_id) {
        window_status::sync_window_title_for_session(&session);
    }

    Ok(())
}

fn transcript_has_title(session_id: &str) -> Result<bool> {
    let Some(session) = store::load_session(session_id)? else {
        return Ok(false);
    };

    claude_sessions::has_transcript_title_entry(&session.cwd, session_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::types::{Engine, Session, SessionStatus};
    use crate::shared::structured_output;
    use indoc::indoc;
    use rstest::rstest;
    use std::path::{Path, PathBuf};
    use tempfile::TempDir;

    /// Test double for `Backend` that returns a fixed result instead of
    /// spawning a real `claude`/`opencode` subprocess.
    struct StubBackend(std::result::Result<String, String>);

    impl Backend for StubBackend {
        fn generate(
            &self,
            _prompt: &str,
            _field_name: &str,
            _pattern: &str,
        ) -> anyhow::Result<String> {
            self.0.clone().map_err(|e| anyhow::anyhow!(e))
        }
    }

    struct JsonResponseBackend(String);

    impl Backend for JsonResponseBackend {
        fn generate(
            &self,
            _prompt: &str,
            field_name: &str,
            pattern: &str,
        ) -> anyhow::Result<String> {
            structured_output::parse_json_field(self.0.as_bytes(), field_name, pattern)
        }
    }

    struct ClaudeResponseBackend(&'static str);

    impl Backend for ClaudeResponseBackend {
        fn generate(
            &self,
            _prompt: &str,
            field_name: &str,
            pattern: &str,
        ) -> anyhow::Result<String> {
            let response = serde_json::json!({ "result": self.0 }).to_string();
            structured_output::parse_claude_response(response.as_bytes(), field_name, pattern)
        }
    }

    struct TranscriptTitleBackend(PathBuf);

    impl Backend for TranscriptTitleBackend {
        fn generate(
            &self,
            _prompt: &str,
            _field_name: &str,
            _pattern: &str,
        ) -> anyhow::Result<String> {
            fs::write(
                &self.0,
                r#"{"type":"custom-title","customTitle":"Human title"}"#,
            )?;
            Ok("Generated Title".to_string())
        }
    }

    fn create_test_session(id: &str, label: Option<&str>) -> Session {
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
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: label.map(str::to_string),
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: std::collections::BTreeSet::new(),
            pending_agent_task_ids: std::collections::BTreeSet::new(),
            pending_permission_agent_ids: std::collections::BTreeSet::new(),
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

    /// A temp cache root laid out so that, once `XDG_CACHE_HOME` is pointed
    /// at it, `store::sessions_dir()` resolves inside it -- letting
    /// `generate_and_apply`'s real `store` calls round-trip through a real
    /// (but disposable) session record. Mirrors `title_edit.rs`'s
    /// `TempCacheRoot` test helper.
    struct TempCacheRoot {
        #[expect(dead_code, reason = "kept alive to prevent cleanup until dropped")]
        temp_dir: TempDir,
        cache_home: String,
        sessions_dir: PathBuf,
    }

    fn temp_cache_root() -> TempCacheRoot {
        let temp_dir = TempDir::new().expect("temp dir creation should succeed");
        let cache_home = temp_dir.path().to_str().expect("utf8 path").to_string();
        let sessions_dir = temp_dir
            .path()
            .join("armyknife")
            .join("cc")
            .join("sessions");
        TempCacheRoot {
            temp_dir,
            cache_home,
            sessions_dir,
        }
    }

    fn prompt_file(dir: &Path) -> PathBuf {
        let path = dir.join("prompt.txt");
        fs::write(&path, "irrelevant prompt").expect("write prompt file");
        path
    }

    #[rstest]
    fn successful_generation_writes_the_label() {
        let root = temp_cache_root();
        let session = create_test_session("s1", None);
        store::save_session_to(&root.sessions_dir, &session).expect("save should succeed");

        let tmp = TempDir::new().expect("tempdir");
        let prompt_path = prompt_file(tmp.path());
        let args = GenerateTitleDetachedArgs {
            session_id: "s1".to_string(),
            prompt_file: prompt_path.clone(),
            previous_label: None,
            check_transcript_title: false,
        };
        let backend = StubBackend(Ok("Generated Title".to_string()));

        temp_env::with_vars([("XDG_CACHE_HOME", Some(root.cache_home.as_str()))], || {
            generate_and_apply(&args, &backend).expect("generation should succeed");
        });

        let reloaded = store::load_session_from(&root.sessions_dir, "s1")
            .expect("load should succeed")
            .expect("session exists");
        assert_eq!(
            (reloaded.label, prompt_path.exists()),
            (Some("Generated Title".to_string()), false)
        );
    }

    #[rstest]
    fn automatic_generation_does_not_mask_an_older_transcript_title() {
        use crate::commands::agent::claude_sessions;
        let root = temp_cache_root();
        let home_dir = TempDir::new().expect("home directory");
        let cwd = PathBuf::from("/fictional/project");
        let mut session = create_test_session("fixture-title-session", None);
        session.cwd = cwd.clone();
        store::save_session_to(&root.sessions_dir, &session).expect("save should succeed");

        let project_dir = home_dir
            .path()
            .join(".claude")
            .join("projects")
            .join(claude_sessions::encode_project_path(&cwd));
        fs::create_dir_all(&project_dir).expect("project directory");
        let mut transcript =
            String::from(r#"{"type":"custom-title","customTitle":"Existing title"}"#);
        transcript.push('\n');
        for index in 0..1500 {
            transcript.push_str(&format!(
                r#"{{"type":"user","message":{{"content":"fictional padding {index}"}}}}"#
            ));
            transcript.push('\n');
        }
        fs::write(project_dir.join("fixture-title-session.jsonl"), transcript)
            .expect("transcript fixture");

        let args = GenerateTitleDetachedArgs {
            session_id: "fixture-title-session".to_string(),
            prompt_file: prompt_file(home_dir.path()),
            previous_label: None,
            check_transcript_title: true,
        };
        let backend = StubBackend(Ok("Generated Title".to_string()));
        let cache_home = root.cache_home.as_str();
        let home = home_dir.path().to_str().expect("utf8 home");

        temp_env::with_vars(
            [("XDG_CACHE_HOME", Some(cache_home)), ("HOME", Some(home))],
            || generate_and_apply(&args, &backend).expect("generation should succeed"),
        );

        let reloaded = store::load_session_from(&root.sessions_dir, "fixture-title-session")
            .expect("load should succeed")
            .expect("session exists");
        assert_eq!(reloaded.label, None);
    }

    #[test]
    fn automatic_generation_keeps_a_title_added_during_generation() {
        let root = temp_cache_root();
        let home_dir = TempDir::new().expect("home directory");
        let cwd = PathBuf::from("/fictional/project");
        let mut session = create_test_session("fixture-title-race-session", None);
        session.cwd = cwd.clone();
        store::save_session_to(&root.sessions_dir, &session).expect("save should succeed");

        let project_dir = home_dir
            .path()
            .join(".claude")
            .join("projects")
            .join(crate::commands::agent::claude_sessions::encode_project_path(&cwd));
        fs::create_dir_all(&project_dir).expect("project directory");
        let transcript_path = project_dir.join("fixture-title-race-session.jsonl");
        fs::write(&transcript_path, "").expect("transcript fixture");

        let tmp = TempDir::new().expect("prompt directory");
        let args = GenerateTitleDetachedArgs {
            session_id: "fixture-title-race-session".to_string(),
            prompt_file: prompt_file(tmp.path()),
            previous_label: None,
            check_transcript_title: true,
        };
        let backend = TranscriptTitleBackend(transcript_path.clone());
        let cache_home = root.cache_home.as_str();
        let home = home_dir.path().to_str().expect("utf8 home");

        temp_env::with_vars(
            [("XDG_CACHE_HOME", Some(cache_home)), ("HOME", Some(home))],
            || generate_and_apply(&args, &backend).expect("generation should succeed"),
        );

        let reloaded = store::load_session_from(&root.sessions_dir, "fixture-title-race-session")
            .expect("load should succeed")
            .expect("session exists");
        let transcript = fs::read_to_string(transcript_path).expect("transcript should exist");
        assert_eq!(
            (reloaded.label, transcript),
            (
                None,
                r#"{"type":"custom-title","customTitle":"Human title"}"#.to_string()
            ),
        );
    }

    #[rstest]
    fn cas_mismatch_leaves_label_untouched() {
        let root = temp_cache_root();
        let session = create_test_session("s1", Some("Manually Renamed"));
        store::save_session_to(&root.sessions_dir, &session).expect("save should succeed");

        let tmp = TempDir::new().expect("tempdir");
        let args = GenerateTitleDetachedArgs {
            session_id: "s1".to_string(),
            prompt_file: prompt_file(tmp.path()),
            // Snapshot taken before the manual rename above landed.
            previous_label: None,
            check_transcript_title: false,
        };
        let backend = StubBackend(Ok("Generated Title".to_string()));

        temp_env::with_vars([("XDG_CACHE_HOME", Some(root.cache_home.as_str()))], || {
            generate_and_apply(&args, &backend).expect("generation should succeed");
        });

        let reloaded = store::load_session_from(&root.sessions_dir, "s1")
            .expect("load should succeed")
            .expect("session exists");
        assert_eq!(reloaded.label, Some("Manually Renamed".to_string()));
    }

    #[rstest]
    fn backend_failure_leaves_label_untouched() {
        let root = temp_cache_root();
        let session = create_test_session("s1", None);
        store::save_session_to(&root.sessions_dir, &session).expect("save should succeed");

        let tmp = TempDir::new().expect("tempdir");
        let args = GenerateTitleDetachedArgs {
            session_id: "s1".to_string(),
            prompt_file: prompt_file(tmp.path()),
            previous_label: None,
            check_transcript_title: false,
        };
        let backend = StubBackend(Err("claude exited with status 1".to_string()));

        let result =
            temp_env::with_vars([("XDG_CACHE_HOME", Some(root.cache_home.as_str()))], || {
                generate_and_apply(&args, &backend)
            });

        let reloaded = store::load_session_from(&root.sessions_dir, "s1")
            .expect("load should succeed")
            .expect("session exists");
        assert_eq!((result.is_err(), reloaded.label), (true, None));
    }

    #[rstest]
    #[case::json_without_title(r#"{"summary":"Example title"}"#)]
    #[case::prefixed_text("A title suggestion: Example title")]
    #[case::code_block(indoc! {r#"
        ```json
        {"title":"Example title"}
        ```"#})]
    #[case::task_name_prefix("タスク名: 例示用タイトル")]
    fn malformed_structured_response_leaves_label_untouched(#[case] response: &'static str) {
        let root = temp_cache_root();
        let session = create_test_session("s1", Some("Prior title"));
        store::save_session_to(&root.sessions_dir, &session).expect("save should succeed");

        let tmp = TempDir::new().expect("tempdir");
        let args = GenerateTitleDetachedArgs {
            session_id: "s1".to_string(),
            prompt_file: prompt_file(tmp.path()),
            previous_label: Some("Prior title".to_string()),
            check_transcript_title: false,
        };
        let backend = JsonResponseBackend(response.to_string());

        let result =
            temp_env::with_vars([("XDG_CACHE_HOME", Some(root.cache_home.as_str()))], || {
                generate_and_apply(&args, &backend)
            });

        let reloaded = store::load_session_from(&root.sessions_dir, "s1")
            .expect("load should succeed")
            .expect("session exists");
        assert_eq!(
            (result.is_err(), reloaded.label),
            (true, Some("Prior title".to_string())),
        );
    }

    #[rstest]
    #[case::json(r#"{"title":"Example title"}"#)]
    #[case::prefatory_text("A title suggestion: Example title")]
    #[case::code_block(indoc! {r#"
        ```json
        {"title":"Example title"}
        ```"#})]
    #[case::task_name_prefix("タスク名: 例示用タイトル")]
    fn claude_unstructured_response_leaves_label_untouched(#[case] response: &'static str) {
        let root = temp_cache_root();
        let session = create_test_session("s1", Some("Prior title"));
        store::save_session_to(&root.sessions_dir, &session).expect("save should succeed");

        let tmp = TempDir::new().expect("tempdir");
        let args = GenerateTitleDetachedArgs {
            session_id: "s1".to_string(),
            prompt_file: prompt_file(tmp.path()),
            previous_label: Some("Prior title".to_string()),
            check_transcript_title: false,
        };
        let backend = ClaudeResponseBackend(response);

        let result =
            temp_env::with_vars([("XDG_CACHE_HOME", Some(root.cache_home.as_str()))], || {
                generate_and_apply(&args, &backend)
            });

        let reloaded = store::load_session_from(&root.sessions_dir, "s1")
            .expect("load should succeed")
            .expect("session exists");
        assert_eq!(
            (result.is_err(), reloaded.label),
            (true, Some("Prior title".to_string())),
        );
    }

    #[rstest]
    #[case::maximum_length(
        "x".repeat(40),
        (true, Some("x".repeat(40)))
    )]
    #[case::over_maximum_length(
        "x".repeat(41),
        (false, Some("Prior title".to_string()))
    )]
    #[case::multiline(
        indoc! {"
            Example
            Title"}.to_string(),
        (false, Some("Prior title".to_string()))
    )]
    #[case::empty(String::new(), (false, Some("Prior title".to_string())))]
    #[case::whitespace_only(" ".to_string(), (false, Some("Prior title".to_string())))]
    #[case::leading_whitespace(" Example title".to_string(), (false, Some("Prior title".to_string())))]
    fn title_pattern_enforces_length_and_line_boundaries(
        #[case] value: String,
        #[case] expected: (bool, Option<String>),
    ) {
        let root = temp_cache_root();
        let session = create_test_session("s1", Some("Prior title"));
        store::save_session_to(&root.sessions_dir, &session).expect("save should succeed");

        let tmp = TempDir::new().expect("tempdir");
        let args = GenerateTitleDetachedArgs {
            session_id: "s1".to_string(),
            prompt_file: prompt_file(tmp.path()),
            previous_label: Some("Prior title".to_string()),
            check_transcript_title: false,
        };
        let backend = JsonResponseBackend(serde_json::json!({ "title": value }).to_string());

        let result =
            temp_env::with_vars([("XDG_CACHE_HOME", Some(root.cache_home.as_str()))], || {
                generate_and_apply(&args, &backend)
            });

        let reloaded = store::load_session_from(&root.sessions_dir, "s1")
            .expect("load should succeed")
            .expect("session exists");
        assert_eq!((result.is_ok(), reloaded.label), expected);
    }

    #[rstest]
    fn valid_json_response_saves_only_the_title_field() {
        let root = temp_cache_root();
        let session = create_test_session("s1", None);
        store::save_session_to(&root.sessions_dir, &session).expect("save should succeed");

        let tmp = TempDir::new().expect("tempdir");
        let args = GenerateTitleDetachedArgs {
            session_id: "s1".to_string(),
            prompt_file: prompt_file(tmp.path()),
            previous_label: None,
            check_transcript_title: false,
        };
        let backend = JsonResponseBackend(r#"{"title":"Example title"}"#.to_string());

        let result =
            temp_env::with_vars([("XDG_CACHE_HOME", Some(root.cache_home.as_str()))], || {
                generate_and_apply(&args, &backend)
            });

        let reloaded = store::load_session_from(&root.sessions_dir, "s1")
            .expect("load should succeed")
            .expect("session exists");
        assert_eq!(
            (result.is_ok(), reloaded.label),
            (true, Some("Example title".to_string())),
        );
    }

    #[rstest]
    fn missing_prompt_file_returns_error() {
        let root = temp_cache_root();
        let session = create_test_session("s1", None);
        store::save_session_to(&root.sessions_dir, &session).expect("save should succeed");

        let args = GenerateTitleDetachedArgs {
            session_id: "s1".to_string(),
            prompt_file: PathBuf::from("/nonexistent/prompt.txt"),
            previous_label: None,
            check_transcript_title: false,
        };
        let backend = StubBackend(Ok("Generated Title".to_string()));

        let result =
            temp_env::with_vars([("XDG_CACHE_HOME", Some(root.cache_home.as_str()))], || {
                generate_and_apply(&args, &backend)
            });
        assert!(result.is_err());
    }
}
