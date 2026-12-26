use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use chrono::Utc;
use serde_json::Value;

use super::super::bg;
use super::super::resurrect::{PaneResumeSession, resume_command_for};
use super::super::store;
use super::super::types::{Engine, Session, SessionStatus};
use crate::commands::agent::codex_steer;
use crate::infra::tmux;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum RewindMode {
    ConversationAndCode,
    Conversation,
    Code,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ForkedCodexThread {
    pub(super) thread_id: String,
    pub(super) transcript_path: PathBuf,
}

pub(super) trait Host: Send + Sync {
    fn stop_agent(&self, session: &Session) -> Result<()>;
    fn rewind_claude_files(&self, session: &Session, message_id: &str) -> Result<()>;
    fn fork_codex_thread(
        &self,
        session: &Session,
        before_turn_id: &str,
    ) -> Result<ForkedCodexThread>;
    fn move_undelivered(&self, sessions_dir: &Path, from: &str, to: &str) -> Result<()>;
    fn respawn_pane(&self, session: &Session, new_session: &Session) -> Result<()>;
}

pub(super) struct LiveHost;

impl Host for LiveHost {
    fn stop_agent(&self, session: &Session) -> Result<()> {
        crate::commands::agent::stop::stop_agent(session, false).map(|_| ())
    }

    fn rewind_claude_files(&self, session: &Session, message_id: &str) -> Result<()> {
        let output = claude_file_rewind_command(session, message_id)
            .output()
            .context("failed to start Claude Code file rewind")?;
        ensure!(
            output.status.success(),
            "Claude Code file rewind exited with status {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
        Ok(())
    }

    fn fork_codex_thread(
        &self,
        session: &Session,
        before_turn_id: &str,
    ) -> Result<ForkedCodexThread> {
        let (thread_id, transcript_path) =
            codex_steer::fork_thread(&session.session_id, before_turn_id)?;
        Ok(ForkedCodexThread {
            thread_id,
            transcript_path,
        })
    }

    fn move_undelivered(&self, sessions_dir: &Path, from: &str, to: &str) -> Result<()> {
        bg::move_undelivered(sessions_dir, from, to)
    }

    fn respawn_pane(&self, session: &Session, new_session: &Session) -> Result<()> {
        respawn_pane_with_tmux(
            session,
            new_session,
            |socket_path, pane_id, option, value| {
                tmux::set_pane_option_for_socket(socket_path, pane_id, option, value)
                    .map_err(anyhow::Error::from)
            },
            |socket_path, pane_id, cwd, command| {
                tmux::respawn_pane_for_socket(socket_path, pane_id, cwd, command)
                    .map_err(anyhow::Error::from)
            },
        )
    }
}

fn respawn_pane_with_tmux(
    session: &Session,
    new_session: &Session,
    set_pane_option: impl FnOnce(Option<&str>, &str, &str, &str) -> Result<()>,
    respawn_pane: impl FnOnce(Option<&str>, &str, &Path, &str) -> Result<()>,
) -> Result<()> {
    let Some(tmux_info) = session.tmux_info.as_ref() else {
        bail!("session has no tmux pane");
    };
    ensure!(
        new_session.cwd.is_dir(),
        "session working directory does not exist: {}",
        new_session.cwd.display()
    );
    set_pane_option(
        tmux_info.socket_path.as_deref(),
        &tmux_info.pane_id,
        super::super::types::TMUX_SESSION_OPTION,
        &new_session.session_id,
    )?;
    let pane_session = PaneResumeSession {
        session_id: new_session.session_id.clone(),
        ancestor_session_ids: new_session.ancestor_session_ids.clone(),
        engine: Some(new_session.engine),
        launched_with_vibe: new_session.launched_with_vibe,
        work_type: new_session.work_type.clone(),
    };
    let command = resume_command_for(&pane_session, new_session.engine, false)
        .context("could not build the session resume command")?;
    respawn_pane(
        tmux_info.socket_path.as_deref(),
        &tmux_info.pane_id,
        &new_session.cwd,
        &command,
    )?;
    Ok(())
}

fn claude_file_rewind_command(session: &Session, message_id: &str) -> std::process::Command {
    let mut command = crate::shared::command::new("claude");
    command
        .current_dir(&session.cwd)
        .env("CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING", "true")
        .args([
            "-p",
            "--resume",
            &session.session_id,
            "--rewind-files",
            message_id,
        ]);
    command
}

pub(super) fn can_rewind(session: &Session) -> bool {
    session.is_idle() && session.tmux_info.is_some() && !session.sweep_signaled
}

#[derive(Debug, thiserror::Error)]
#[error("session cannot be rewound")]
pub(super) struct SessionNotRewindableError;

pub(super) fn rewind_session(
    sessions_dir: &Path,
    session: &Session,
    message_id: &str,
    mode: RewindMode,
    host: &dyn Host,
) -> Result<Session> {
    ensure!(!message_id.trim().is_empty(), "message ID is required");
    let _session_wake_lock = store::lock_session_for_wake(sessions_dir, &session.session_id)?;
    let session = store::load_session_from(sessions_dir, &session.session_id)?
        .context("session no longer exists")?;
    if !can_rewind(&session) {
        return Err(SessionNotRewindableError.into());
    }
    ensure!(
        session.cwd.is_dir(),
        "session working directory does not exist: {}",
        session.cwd.display()
    );
    if session.engine == Engine::Codex {
        ensure!(
            mode == RewindMode::Conversation,
            "Codex only supports conversation rewind"
        );
    }
    if session.engine == Engine::Claude {
        let source = session
            .transcript_path
            .as_deref()
            .context("Claude Code session has no transcript path")?;
        validate_claude_user_message(source, message_id)?;
    }

    let session = mark_rewind_started(sessions_dir, &session.session_id)?;
    if let Err(error) = host.stop_agent(&session) {
        if let Err(marker_error) = clear_rewind_marker(sessions_dir, &session.session_id) {
            return Err(error).context(format!(
                "could not clear the rewind marker after stop failed: {marker_error:#}"
            ));
        }
        return Err(error);
    }

    let (session_id, transcript_path) = match fork_engine_history(&session, message_id, mode, host)
    {
        Ok(fork) => fork,
        Err(error) => {
            pause_session_after_rewind_failure(sessions_dir, &session.session_id, &error)?;
            return Err(error);
        }
    };

    let latest_session = match store::load_session_from(sessions_dir, &session.session_id) {
        Ok(Some(latest)) => latest,
        Ok(None) => {
            let error = anyhow::anyhow!("session no longer exists after stopping the agent");
            pause_session_after_rewind_failure(sessions_dir, &session.session_id, &error)?;
            return Err(error);
        }
        Err(error) => {
            pause_session_after_rewind_failure(sessions_dir, &session.session_id, &error)?;
            return Err(error);
        }
    };
    let (stopped_session, forked_session) =
        sessions_after_rewind(latest_session, session_id, transcript_path);

    if let Err(error) = store::save_rewind_sessions(sessions_dir, &stopped_session, &forked_session)
    {
        if session.engine == Engine::Claude
            && let Some(transcript_path) = forked_session.transcript_path.as_deref()
        {
            let _ = fs::remove_file(transcript_path);
        }
        pause_session_after_rewind_failure(sessions_dir, &session.session_id, &error)?;
        return Err(error);
    }
    // Before the respawn, so that the fork's session start finds the messages.
    if let Err(error) = host.move_undelivered(
        sessions_dir,
        &session.session_id,
        &forked_session.session_id,
    ) {
        tracing::warn!(
            event = "agent.watch_web.rewind.undelivered_move_failed",
            original_session_id = %session.session_id,
            forked_session_id = %forked_session.session_id,
            error = %format!("{error:#}"),
        );
    }
    if let Err(error) = host.respawn_pane(&session, &forked_session) {
        tracing::error!(
            event = "agent.watch_web.rewind.respawn_failed",
            original_session_id = %session.session_id,
            forked_session_id = %forked_session.session_id,
            error = %error,
        );
        return Err(error);
    }
    Ok(forked_session)
}

fn fork_engine_history(
    session: &Session,
    message_id: &str,
    mode: RewindMode,
    host: &dyn Host,
) -> Result<(String, PathBuf)> {
    match session.engine {
        Engine::Claude => {
            let (fork_id, transcript_path) = create_claude_fork(
                session,
                message_id,
                matches!(
                    mode,
                    RewindMode::ConversationAndCode | RewindMode::Conversation
                ),
            )?;
            if matches!(mode, RewindMode::ConversationAndCode | RewindMode::Code)
                && let Err(error) = host.rewind_claude_files(session, message_id)
            {
                fs::remove_file(&transcript_path)
                    .context("failed to remove the incomplete Claude Code fork transcript")?;
                return Err(error);
            }
            Ok((fork_id, transcript_path))
        }
        Engine::Codex => {
            let fork = host.fork_codex_thread(session, message_id)?;
            Ok((fork.thread_id, fork.transcript_path))
        }
    }
}

fn sessions_after_rewind(
    latest_session: Session,
    fork_session_id: String,
    transcript_path: PathBuf,
) -> (Session, Session) {
    let now = Utc::now();
    let mut stopped_session = latest_session.clone();
    stopped_session.status = SessionStatus::Ended;
    stopped_session.updated_at = now;
    stopped_session.read_at = None;
    stopped_session.sweep_signaled = false;

    let mut forked_session = latest_session;
    forked_session.session_id = fork_session_id;
    forked_session.transcript_path = Some(transcript_path);
    forked_session.status = SessionStatus::Stopped;
    forked_session.created_at = now;
    forked_session.updated_at = now;
    forked_session.read_at = None;
    forked_session.agent_status = None;
    forked_session.agent_status_clear_pending = false;
    forked_session.current_tool = None;
    forked_session.persistent_skill = None;
    forked_session.pending_bg_task_ids.clear();
    forked_session.pending_agent_task_ids.clear();
    forked_session.pending_permission_agent_ids.clear();
    forked_session.pending_permission_request_ids.clear();
    forked_session.pending_human_review_ids.clear();
    forked_session.sweep_signaled = false;

    (stopped_session, forked_session)
}

fn mark_rewind_started(sessions_dir: &Path, session_id: &str) -> Result<Session> {
    let mut marked_session = None;
    store::update_session_in(sessions_dir, session_id, |session| {
        if !can_rewind(session) {
            return false;
        }
        session.sweep_signaled = true;
        session.updated_at = Utc::now();
        marked_session = Some(session.clone());
        true
    })?;
    marked_session.ok_or_else(|| anyhow::Error::new(SessionNotRewindableError))
}

fn clear_rewind_marker(sessions_dir: &Path, session_id: &str) -> Result<()> {
    store::update_session_in(sessions_dir, session_id, |session| {
        if !session.sweep_signaled {
            return false;
        }
        session.sweep_signaled = false;
        session.updated_at = Utc::now();
        true
    })
}

fn pause_session_after_rewind_failure(
    sessions_dir: &Path,
    session_id: &str,
    operation_error: &anyhow::Error,
) -> Result<()> {
    store::update_session_in(sessions_dir, session_id, |session| {
        if session.status == SessionStatus::Paused && !session.sweep_signaled {
            return false;
        }
        session.status = SessionStatus::Paused;
        session.sweep_signaled = false;
        session.updated_at = Utc::now();
        true
    })
    .with_context(|| {
        format!("could not preserve the paused session after rewind failed: {operation_error:#}")
    })
}

fn create_claude_fork(
    session: &Session,
    message_id: &str,
    truncate_before_message: bool,
) -> Result<(String, PathBuf)> {
    let source = session
        .transcript_path
        .as_deref()
        .context("Claude Code session has no transcript path")?;
    let fork_id = uuid::Uuid::new_v4().to_string();
    let target = source
        .parent()
        .context("Claude Code transcript has no parent directory")?
        .join(format!("{fork_id}.jsonl"));
    write_claude_fork(
        source,
        &target,
        message_id,
        &fork_id,
        truncate_before_message,
    )?;
    Ok((fork_id, target))
}

fn validate_claude_user_message(source: &Path, message_id: &str) -> Result<()> {
    let source_file = fs::File::open(source)
        .with_context(|| format!("failed to open Claude Code transcript {}", source.display()))?;
    for line in BufReader::new(source_file).lines() {
        let line = line?;
        let record: Value = serde_json::from_str(&line)
            .with_context(|| format!("invalid JSON in transcript {}", source.display()))?;
        if record.get("uuid").and_then(Value::as_str) == Some(message_id) {
            ensure!(
                record.get("type").and_then(Value::as_str) == Some("user"),
                "selected message is not a user message"
            );
            return Ok(());
        }
    }
    bail!("selected message is not in the Claude Code transcript")
}

fn write_claude_fork(
    source: &Path,
    target: &Path,
    message_id: &str,
    fork_id: &str,
    truncate_before_message: bool,
) -> Result<()> {
    validate_claude_user_message(source, message_id)?;
    let source_file = fs::File::open(source)
        .with_context(|| format!("failed to open Claude Code transcript {}", source.display()))?;
    let mut target_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)
        .with_context(|| {
            format!(
                "failed to create Claude Code transcript {}",
                target.display()
            )
        })?;
    let result = (|| {
        for line in BufReader::new(source_file).lines() {
            let line = line?;
            let mut record: Value = serde_json::from_str(&line)
                .with_context(|| format!("invalid JSON in transcript {}", source.display()))?;
            if record.get("uuid").and_then(Value::as_str) == Some(message_id)
                && truncate_before_message
            {
                break;
            }
            if let Some(session_id) = record.get_mut("sessionId") {
                *session_id = Value::String(fork_id.to_owned());
            }
            serde_json::to_writer(&mut target_file, &record)?;
            target_file.write_all(b"\n")?;
        }
        target_file.flush()?;
        Ok(())
    })();
    if result.is_err() {
        drop(target_file);
        let _ = fs::remove_file(target);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use indoc::indoc;
    use std::sync::Mutex;
    use tempfile::TempDir;

    struct FakeHost {
        calls: Mutex<Vec<Value>>,
        codex_fork: Mutex<Option<ForkedCodexThread>>,
        agent_process_running: bool,
        move_fails: bool,
    }

    impl FakeHost {
        fn new() -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                codex_fork: Mutex::new(None),
                agent_process_running: true,
                move_fails: false,
            }
        }

        fn with_codex_fork(fork: ForkedCodexThread) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                codex_fork: Mutex::new(Some(fork)),
                agent_process_running: true,
                move_fails: false,
            }
        }

        fn with_failing_move(mut self) -> Self {
            self.move_fails = true;
            self
        }

        fn without_agent_process(mut self) -> Self {
            self.agent_process_running = false;
            self
        }
    }

    impl Host for FakeHost {
        fn stop_agent(&self, session: &Session) -> Result<()> {
            if self.agent_process_running {
                self.calls
                    .lock()
                    .unwrap()
                    .push(serde_json::json!({"stop": session.session_id}));
            }
            Ok(())
        }

        fn rewind_claude_files(&self, session: &Session, message_id: &str) -> Result<()> {
            self.calls
                .lock()
                .unwrap()
                .push(serde_json::json!({"rewindFiles": [session.session_id, message_id]}));
            Ok(())
        }

        fn fork_codex_thread(
            &self,
            session: &Session,
            before_turn_id: &str,
        ) -> Result<ForkedCodexThread> {
            self.calls.lock().unwrap().push(serde_json::json!({
                "forkCodex": [session.session_id, before_turn_id],
            }));
            self.codex_fork
                .lock()
                .unwrap()
                .clone()
                .context("unexpected Codex fork")
        }

        fn move_undelivered(&self, _sessions_dir: &Path, from: &str, to: &str) -> Result<()> {
            self.calls
                .lock()
                .unwrap()
                .push(serde_json::json!({"moveUndelivered": [from, to]}));
            ensure!(!self.move_fails, "fixture move failure");
            Ok(())
        }

        fn respawn_pane(&self, session: &Session, new_session: &Session) -> Result<()> {
            self.calls
                .lock()
                .unwrap()
                .push(serde_json::json!({"respawn": [session.session_id, new_session.session_id]}));
            Ok(())
        }
    }

    #[test]
    fn cuts_claude_transcript_before_the_selected_user_message_and_keeps_source_unchanged() {
        let directory = TempDir::new().unwrap();
        let source = directory.path().join("original.jsonl");
        let target = directory.path().join("fork.jsonl");
        let original = indoc! {r#"
            {"uuid":"fixture-before","sessionId":"fixture-old","type":"user","message":{"content":"Earlier request."}}
            {"uuid":"fixture-selected","sessionId":"fixture-old","type":"user","message":{"content":"Selected request."}}
            {"uuid":"fixture-after","sessionId":"fixture-old","type":"assistant","message":{"content":[{"type":"text","text":"Later response."}]}}
        "#};
        fs::write(&source, original).unwrap();

        write_claude_fork(&source, &target, "fixture-selected", "fixture-new", true).unwrap();

        let target_records = fs::read_to_string(&target)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>();

        assert_eq!(
            (fs::read_to_string(&source).unwrap(), target_records),
            (
                original.to_string(),
                vec![serde_json::json!({
                    "uuid": "fixture-before",
                    "sessionId": "fixture-new",
                    "type": "user",
                    "message": {"content": "Earlier request."}
                })],
            ),
        );
    }

    #[test]
    fn claude_file_rewind_enables_sdk_checkpointing_without_starting_a_process() {
        let session = test_session();
        let command = claude_file_rewind_command(&session, "fixture-message-id");
        let actual = (
            command
                .get_args()
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            command.get_current_dir().map(Path::to_path_buf),
            command
                .get_envs()
                .map(|(name, value)| {
                    (
                        name.to_string_lossy().into_owned(),
                        value.map(|value| value.to_string_lossy().into_owned()),
                    )
                })
                .collect::<Vec<_>>(),
        );

        assert_eq!(
            actual,
            (
                vec![
                    "-p",
                    "--resume",
                    "fixture-session",
                    "--rewind-files",
                    "fixture-message-id",
                ]
                .into_iter()
                .map(str::to_string)
                .collect::<Vec<_>>(),
                Some(std::env::temp_dir()),
                vec![(
                    "CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING".to_string(),
                    Some("true".to_string()),
                )],
            ),
        );
    }

    #[test]
    fn respawn_passes_the_fork_directory_to_tmux() {
        let directory = TempDir::new().unwrap();
        let mut session = test_session();
        session.cwd = directory.path().to_path_buf();
        let mut new_session = session.clone();
        new_session.session_id = "fixture-fork".to_string();
        new_session.cwd = directory.path().to_path_buf();
        let pane_session = PaneResumeSession {
            session_id: new_session.session_id.clone(),
            ancestor_session_ids: new_session.ancestor_session_ids.clone(),
            engine: Some(new_session.engine),
            launched_with_vibe: new_session.launched_with_vibe,
            work_type: new_session.work_type.clone(),
        };
        let expected_command =
            resume_command_for(&pane_session, new_session.engine, false).unwrap();
        let calls = std::cell::RefCell::new(Vec::new());

        let result = respawn_pane_with_tmux(
            &session,
            &new_session,
            |socket_path, pane_id, option, value| {
                calls.borrow_mut().push(serde_json::json!({
                    "setPaneOption": [socket_path, pane_id, option, value],
                }));
                Ok(())
            },
            |socket_path, pane_id, cwd, command| {
                calls.borrow_mut().push(serde_json::json!({
                    "respawnPane": [socket_path, pane_id, cwd.display().to_string(), command],
                }));
                Ok(())
            },
        );

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                calls.into_inner()
            ),
            (
                Ok(()),
                vec![
                    serde_json::json!({
                        "setPaneOption": [
                            "/tmp/fixture.sock",
                            "%7",
                            crate::commands::agent::types::TMUX_SESSION_OPTION,
                            "fixture-fork",
                        ],
                    }),
                    serde_json::json!({
                        "respawnPane": [
                            "/tmp/fixture.sock",
                            "%7",
                            directory.path().display().to_string(),
                            expected_command,
                        ],
                    }),
                ],
            ),
        );
    }

    #[test]
    fn missing_fork_directory_leaves_the_tmux_pane_untouched() {
        let directory = TempDir::new().unwrap();
        let session = test_session();
        let mut new_session = session.clone();
        new_session.cwd = directory.path().join("missing");
        let tmux_call_count = std::cell::Cell::new(0);

        let result = respawn_pane_with_tmux(
            &session,
            &new_session,
            |_, _, _, _| {
                tmux_call_count.set(tmux_call_count.get() + 1);
                Ok(())
            },
            |_, _, _, _| {
                tmux_call_count.set(tmux_call_count.get() + 1);
                Ok(())
            },
        );

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                tmux_call_count.get(),
            ),
            (
                Err(format!(
                    "session working directory does not exist: {}",
                    new_session.cwd.display()
                )),
                0,
            ),
        );
    }

    #[test]
    fn rewind_rejects_a_missing_directory_before_stopping_the_session() {
        let directory = TempDir::new().unwrap();
        let mut session = test_session();
        session.engine = Engine::Codex;
        session.status = SessionStatus::Stopped;
        session.cwd = directory.path().join("missing");
        store::save_session_to(directory.path(), &session).unwrap();
        let fork_transcript_path = directory.path().join("fork.jsonl");
        let host = FakeHost::with_codex_fork(ForkedCodexThread {
            thread_id: "fixture-fork".to_string(),
            transcript_path: fork_transcript_path,
        });

        let result = rewind_session(
            directory.path(),
            &session,
            "fixture-turn",
            RewindMode::Conversation,
            &host,
        );
        let stored_session = store::load_session_from(directory.path(), &session.session_id)
            .unwrap()
            .unwrap();

        assert_eq!(
            (
                result.err().map(|error| error.to_string()),
                host.calls.lock().unwrap().clone(),
                stored_session.status,
            ),
            (
                Some(format!(
                    "session working directory does not exist: {}",
                    session.cwd.display()
                )),
                Vec::new(),
                SessionStatus::Stopped,
            ),
        );
    }

    #[rstest::rstest]
    #[case::stopped(SessionStatus::Stopped, true, false)]
    #[case::paused_without_agent_process(SessionStatus::Paused, false, false)]
    #[case::moving_saved_messages_fails(SessionStatus::Stopped, true, true)]
    fn codex_rewinds_before_the_selected_turn_and_respawns_the_fork(
        #[case] status: SessionStatus,
        #[case] agent_process_running: bool,
        #[case] move_fails: bool,
    ) {
        let directory = TempDir::new().unwrap();
        let mut session = test_session();
        session.engine = Engine::Codex;
        session.status = status;
        store::save_session_to(directory.path(), &session).unwrap();
        let transcript_path = directory.path().join("codex-fork.jsonl");
        let mut host = FakeHost::with_codex_fork(ForkedCodexThread {
            thread_id: "fixture-fork".to_string(),
            transcript_path: transcript_path.clone(),
        });
        if !agent_process_running {
            host = host.without_agent_process();
        }

        if move_fails {
            host = host.with_failing_move();
        }

        let forked = rewind_session(
            directory.path(),
            &session,
            "fixture-turn",
            RewindMode::Conversation,
            &host,
        )
        .unwrap();
        let previous = store::load_session_from(directory.path(), &session.session_id)
            .unwrap()
            .unwrap();

        let mut expected_calls = Vec::new();
        if agent_process_running {
            expected_calls.push(serde_json::json!({"stop": "fixture-session"}));
        }
        expected_calls.extend([
            serde_json::json!({"forkCodex": ["fixture-session", "fixture-turn"]}),
            serde_json::json!({"moveUndelivered": ["fixture-session", "fixture-fork"]}),
            serde_json::json!({"respawn": ["fixture-session", "fixture-fork"]}),
        ]);

        assert_eq!(
            (
                forked.session_id,
                forked.transcript_path,
                forked.status,
                forked.ancestor_session_ids,
                previous.status,
                previous.sweep_signaled,
                host.calls.lock().unwrap().clone(),
            ),
            (
                "fixture-fork".to_string(),
                Some(transcript_path.clone()),
                SessionStatus::Stopped,
                vec!["fixture-ancestor".to_string()],
                SessionStatus::Ended,
                false,
                expected_calls,
            ),
        );
    }

    #[test]
    fn code_only_rewinds_files_and_keeps_the_full_conversation() {
        let directory = TempDir::new().unwrap();
        let source = directory.path().join("original.jsonl");
        let original = indoc! {r#"
            {"uuid":"fixture-before","sessionId":"fixture-session","type":"user","message":{"content":"Earlier request."}}
            {"uuid":"fixture-selected","sessionId":"fixture-session","type":"user","message":{"content":"Selected request."}}
            {"uuid":"fixture-after","sessionId":"fixture-session","type":"assistant","message":{"content":[{"type":"text","text":"Later response."}]}}
        "#};
        fs::write(&source, original).unwrap();
        let mut session = test_session();
        session.transcript_path = Some(source.clone());
        session.status = SessionStatus::Stopped;
        store::save_session_to(directory.path(), &session).unwrap();
        let host = FakeHost::new();

        let forked = rewind_session(
            directory.path(),
            &session,
            "fixture-selected",
            RewindMode::Code,
            &host,
        )
        .unwrap();

        let fork_records = fs::read_to_string(forked.transcript_path.as_ref().unwrap())
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>();
        let calls = host.calls.lock().unwrap().clone();
        let forked_session_id = forked.session_id.clone();

        let previous = store::load_session_from(directory.path(), &session.session_id)
            .unwrap()
            .unwrap();

        let mut actual = serde_json::json!({
            "forkedSessionId": forked.session_id,
            "forkedStatus": forked.status,
            "previousStatus": previous.status,
            "previousSweepSignaled": previous.sweep_signaled,
            "ancestorSessionIds": forked.ancestor_session_ids,
            "source": fs::read_to_string(source).unwrap(),
            "forkRecords": fork_records,
            "calls": calls,
        });
        normalize_fork_session_id_value(&mut actual, &forked_session_id);

        assert_eq!(
            actual,
            serde_json::json!({
                "forkedSessionId": "<fork-session>",
                "forkedStatus": SessionStatus::Stopped,
                "previousStatus": SessionStatus::Ended,
                "previousSweepSignaled": false,
                "ancestorSessionIds": ["fixture-ancestor"],
                "source": original,
                "forkRecords": [
                    serde_json::json!({
                        "uuid": "fixture-before",
                        "sessionId": "<fork-session>",
                        "type": "user",
                        "message": {"content": "Earlier request."}
                    }),
                    serde_json::json!({
                        "uuid": "fixture-selected",
                        "sessionId": "<fork-session>",
                        "type": "user",
                        "message": {"content": "Selected request."}
                    }),
                    serde_json::json!({
                        "uuid": "fixture-after",
                        "sessionId": "<fork-session>",
                        "type": "assistant",
                        "message": {"content": [{"type": "text", "text": "Later response."}]}
                    }),
                ],
                "calls": [
                    serde_json::json!({"stop": "fixture-session"}),
                    serde_json::json!({"rewindFiles": ["fixture-session", "fixture-selected"]}),
                    serde_json::json!({"moveUndelivered": ["fixture-session", "<fork-session>"]}),
                    serde_json::json!({"respawn": ["fixture-session", "<fork-session>"]}),
                ],
            }),
        );
    }

    #[rstest::rstest]
    #[case::conversation_and_code(RewindMode::ConversationAndCode, true)]
    #[case::conversation_only(RewindMode::Conversation, false)]
    fn conversation_modes_cut_history_before_the_selected_message(
        #[case] mode: RewindMode,
        #[case] rewind_files: bool,
    ) {
        let directory = TempDir::new().unwrap();
        let source = directory.path().join("original.jsonl");
        let original = indoc! {r#"
            {"uuid":"fixture-before","sessionId":"fixture-session","type":"user","message":{"content":"Earlier request."}}
            {"uuid":"fixture-selected","sessionId":"fixture-session","type":"user","message":{"content":"Selected request."}}
            {"uuid":"fixture-after","sessionId":"fixture-session","type":"assistant","message":{"content":[{"type":"text","text":"Later response."}]}}
        "#};
        fs::write(&source, original).unwrap();
        let mut session = test_session();
        session.transcript_path = Some(source.clone());
        session.status = SessionStatus::Stopped;
        store::save_session_to(directory.path(), &session).unwrap();
        let host = FakeHost::new();

        let forked =
            rewind_session(directory.path(), &session, "fixture-selected", mode, &host).unwrap();

        let fork_records = fs::read_to_string(forked.transcript_path.as_ref().unwrap())
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>();
        let calls = host.calls.lock().unwrap().clone();
        let forked_session_id = forked.session_id.clone();
        let mut expected_calls = vec![serde_json::json!({"stop": "fixture-session"})];
        if rewind_files {
            expected_calls
                .push(serde_json::json!({"rewindFiles": ["fixture-session", "fixture-selected"]}));
        }
        expected_calls.extend([
            serde_json::json!({"moveUndelivered": ["fixture-session", "<fork-session>"]}),
            serde_json::json!({"respawn": ["fixture-session", "<fork-session>"]}),
        ]);
        let previous = store::load_session_from(directory.path(), &session.session_id)
            .unwrap()
            .unwrap();
        let mut actual = serde_json::json!({
            "forkedSessionId": forked.session_id,
            "source": fs::read_to_string(&source).unwrap(),
            "forkRecords": fork_records,
            "calls": calls,
            "previousStatus": previous.status,
        });
        normalize_fork_session_id_value(&mut actual, &forked_session_id);

        assert_eq!(
            actual,
            serde_json::json!({
                "forkedSessionId": "<fork-session>",
                "source": original,
                "forkRecords": [serde_json::json!({
                    "uuid": "fixture-before",
                    "sessionId": "<fork-session>",
                    "type": "user",
                    "message": {"content": "Earlier request."}
                })],
                "calls": expected_calls,
                "previousStatus": SessionStatus::Ended,
            }),
        );
    }

    #[test]
    fn rejects_a_transcript_record_that_is_not_a_user_message() {
        let directory = TempDir::new().unwrap();
        let source = directory.path().join("original.jsonl");
        fs::write(
            &source,
            r#"{"uuid":"fixture-selected","sessionId":"fixture-session","type":"assistant"}"#,
        )
        .unwrap();

        assert_eq!(
            validate_claude_user_message(&source, "fixture-selected")
                .err()
                .map(|error| error.to_string()),
            Some("selected message is not a user message".to_string()),
        );
    }

    #[rstest::rstest]
    #[case::running(SessionStatus::Running, false, false)]
    #[case::waiting_input(SessionStatus::WaitingInput, false, false)]
    #[case::ended(SessionStatus::Ended, false, false)]
    #[case::stopped_during_sweep(SessionStatus::Stopped, true, false)]
    #[case::stopped_with_pending_task(SessionStatus::Stopped, false, true)]
    fn rejects_rewind_when_session_is_not_rewindable(
        #[case] status: SessionStatus,
        #[case] sweep_signaled: bool,
        #[case] has_pending_bg_task: bool,
    ) {
        let mut session = test_session();
        session.status = status;
        session.sweep_signaled = sweep_signaled;
        if has_pending_bg_task {
            session
                .pending_bg_task_ids
                .insert("fixture-task".to_string());
        }
        let directory = TempDir::new().unwrap();
        store::save_session_to(directory.path(), &session).unwrap();
        let host = FakeHost::new();

        let result = rewind_session(
            directory.path(),
            &session,
            "fixture-message-id",
            RewindMode::Conversation,
            &host,
        );

        assert_eq!(
            (
                result.err().map(|error| error.to_string()),
                host.calls.lock().unwrap().clone()
            ),
            (Some("session cannot be rewound".to_string()), Vec::new()),
        );
    }

    #[test]
    fn rejects_rewind_when_the_stored_session_started_after_it_was_loaded() {
        let directory = TempDir::new().unwrap();
        let session = test_session();
        store::save_session_to(directory.path(), &session).unwrap();
        let mut running_session = session.clone();
        running_session.status = SessionStatus::Running;
        store::save_session_to(directory.path(), &running_session).unwrap();
        let host = FakeHost::new();

        let result = rewind_session(
            directory.path(),
            &session,
            "fixture-message-id",
            RewindMode::Conversation,
            &host,
        );

        assert_eq!(
            (
                result.err().map(|error| error.to_string()),
                host.calls.lock().unwrap().clone(),
                store::load_session_from(directory.path(), &session.session_id)
                    .unwrap()
                    .unwrap()
                    .status,
            ),
            (
                Some("session cannot be rewound".to_string()),
                Vec::new(),
                SessionStatus::Running,
            ),
        );
    }

    fn normalize_fork_session_id_value(value: &mut Value, fork_session_id: &str) {
        match value {
            Value::String(value) if value == fork_session_id => {
                *value = "<fork-session>".to_string();
            }
            Value::Array(values) => {
                for value in values {
                    normalize_fork_session_id_value(value, fork_session_id);
                }
            }
            Value::Object(values) => {
                for value in values.values_mut() {
                    normalize_fork_session_id_value(value, fork_session_id);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }

    fn test_session() -> Session {
        Session {
            launch_id: None,
            session_id: "fixture-session".to_string(),
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: std::env::temp_dir(),
            transcript_path: None,
            tty: None,
            tmux_info: Some(crate::commands::agent::types::TmuxInfo {
                session_name: "fixture".to_string(),
                window_name: "fixture".to_string(),
                window_index: 0,
                pane_id: "%7".to_string(),
                socket_path: Some("/tmp/fixture.sock".to_string()),
            }),
            status: SessionStatus::WaitingInput,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: Some("Fixture session".to_string()),
            work_type: None,
            vibe_enabled: false,
            launched_with_vibe: false,
            work_type_pinned: false,
            child_launch: Default::default(),
            ancestor_session_ids: vec!["fixture-ancestor".to_string()],
            pending_bg_task_ids: Default::default(),
            pending_agent_task_ids: Default::default(),
            pending_permission_agent_ids: Default::default(),
            status_after_permission: None,
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            engine: Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }
}
