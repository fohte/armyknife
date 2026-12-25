use std::path::Path;

use anyhow::{Context, Result};

use super::ProcessResult;
use super::side_effects::PromptResender;
use crate::commands::agent::store::{self, held_prompts};
use crate::commands::agent::types::{Engine, HookInput, Session};
use crate::commands::agent::watch_web::{add_queued_prompt_marker, queued_prompt_id};

/// Records that Claude Code is reading a watch-web message, unless the hook has to refuse it.
///
/// Fails open: the message then reaches the agent like any other.
pub(super) fn refuse_prompt(
    sessions_dir: &Path,
    input: &HookInput,
    resender: Option<&PromptResender>,
) -> Option<ProcessResult> {
    if input.engine != Engine::Claude || input.agent_id.is_some() {
        return None;
    }
    let prompt = input.prompt.as_deref()?;
    // The marker ends the sent text, but a launch prompt has more lines after it.
    let message_id = prompt.lines().rev().find_map(queued_prompt_id)?;
    if send_again(sessions_dir, input, prompt, message_id, resender) {
        return Some(ProcessResult::PromptResent);
    }
    let session_id = &input.session_id;
    let read = held_prompts::mark_read(sessions_dir, session_id, message_id);
    match read {
        Ok(true) => None,
        Ok(false) => {
            let prompt_id = input.prompt_id.as_deref().unwrap_or_default();
            if let Err(error) =
                held_prompts::request_resend(sessions_dir, session_id, message_id, prompt_id)
            {
                tracing::warn!(
                    event = "agent.hook.watch_web_prompt_resend_request_failed",
                    session = %session_id,
                    error = %error,
                );
            }
            Some(ProcessResult::PromptCancelled)
        }
        Err(error) => {
            tracing::warn!(
                event = "agent.hook.watch_web_prompt_read_record_failed",
                session = %session_id,
                error = %error,
            );
            None
        }
    }
}

/// Sends a message that waited behind a refused one once more, as a new prompt: Claude Code starts
/// no turn for the rest of a batch whose first prompt was refused. `true` when it was sent.
fn send_again(
    sessions_dir: &Path,
    input: &HookInput,
    prompt: &str,
    message_id: &str,
    resender: Option<&PromptResender>,
) -> bool {
    let send = || -> Result<bool> {
        let session_id = &input.session_id;
        let Some(refused_under) =
            held_prompts::take_resend_request(sessions_dir, session_id, message_id)?
        else {
            return Ok(false);
        };
        // Inside a running turn, which reads on by itself.
        if input.prompt_id.as_deref() == Some(refused_under.as_str()) {
            return Ok(false);
        }
        let resender = resender.context("no way to send the message")?;
        // Claude Code may put its own text around the sent one.
        let marker = store::watch_web_user_marker_from(sessions_dir, session_id)?
            .context("the session has no user marker")?;
        let end_marker = add_queued_prompt_marker("", message_id);
        let text = prompt
            .find(&marker)
            .zip(prompt.rfind(&end_marker))
            .and_then(|(start, end)| prompt.get(start..end + end_marker.len()))
            .context("the prompt does not hold the sent text")?;
        resender(session_id, text)?;
        Ok(true)
    };
    send().unwrap_or_else(|error| {
        tracing::warn!(
            event = "agent.hook.watch_web_prompt_resend_failed",
            session = %input.session_id,
            error = %error,
        );
        false
    })
}

pub(super) fn claim_launch_prompt(sessions_dir: &Path, session: &Session) {
    let Some(launch_id) = session.launch_id.as_deref() else {
        return;
    };
    if let Err(error) =
        store::claim_watch_web_launch_prompt_from(sessions_dir, launch_id, &session.session_id)
    {
        tracing::warn!(
            event = "agent.hook.watch_web_launch_prompt_claim_failed",
            session = %session.session_id,
            launch_id,
            error = %error,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use chrono::{DateTime, TimeZone, Utc};
    use indoc::{formatdoc, indoc};
    use rstest::rstest;

    use super::super::ProcessResult;
    use super::super::side_effects::SideEffects;
    use super::refuse_prompt;
    use crate::commands::agent::store::{self, held_prompts};
    use crate::commands::agent::types::{HookEvent, HookInput};
    use crate::commands::agent::watch_web_user_marker::prefix_message;
    use crate::shared::env_var::EnvVars;

    fn prompt_input(prompt: &str) -> HookInput {
        serde_json::from_value(serde_json::json!({
            "session_id": "test-123",
            "cwd": "/fixture/project",
            "prompt": prompt,
        }))
        .expect("prompt input should be valid")
    }

    #[rstest]
    #[case::cancelled(
        indoc! {"
            first
            <!-- armyknife-queued-prompt-id:fixture-message -->"},
        true,
        (ProcessResult::PromptCancelled, false, true)
    )]
    #[case::cancelled_with_text_after_the_marker(
        indoc! {"
            first
            <!-- armyknife-queued-prompt-id:fixture-message -->
            Added context."},
        true,
        (ProcessResult::PromptCancelled, false, true)
    )]
    #[case::waiting(
        indoc! {"
            first
            <!-- armyknife-queued-prompt-id:fixture-message -->"},
        false,
        (ProcessResult::SessionSaved, true, false)
    )]
    #[case::unknown_message(
        indoc! {"
            first
            <!-- armyknife-queued-prompt-id:other-message -->"},
        false,
        (ProcessResult::SessionSaved, true, true)
    )]
    fn prompt_submit_refuses_only_a_cancelled_message(
        #[case] prompt: &str,
        #[case] cancelled: bool,
        #[case] expected: (ProcessResult, bool, bool),
    ) {
        let sessions_dir = tempfile::TempDir::new().expect("sessions directory should be created");
        let id = store::insert_watch_web_queued_prompt_from(
            sessions_dir.path(),
            "test-123",
            "fixture-message",
            "first",
            &[],
            None,
            Utc::now(),
        )
        .expect("queued prompt should be inserted");
        let cancel = || {
            held_prompts::cancel_handed_over(sessions_dir.path(), "test-123", id)
                .expect("cancel should run")
        };
        if cancelled {
            cancel();
        }

        let result = super::super::process_hook_event_impl_with_env(
            HookEvent::UserPromptSubmit,
            prompt_input(prompt),
            sessions_dir.path(),
            &SideEffects::none(),
            None,
            EnvVars::default(),
        )
        .expect("UserPromptSubmit should be processed");
        let session_saved = store::load_session_from(sessions_dir.path(), "test-123")
            .expect("session should load")
            .is_some();

        // Cancelling stays possible only until the agent reads the message.
        assert_eq!((result, session_saved, cancel()), expected);
    }

    /// Messages handed to one session, of which "fixture-cancelled" was cancelled.
    struct Batch {
        sessions_dir: tempfile::TempDir,
        marker: String,
        sends: Arc<Mutex<Vec<(String, String)>>>,
    }

    impl Batch {
        fn new() -> Self {
            let sessions_dir =
                tempfile::TempDir::new().expect("sessions directory should be created");
            let marker = store::ensure_watch_web_user_marker_from(sessions_dir.path(), "test-123")
                .expect("user marker should be saved");
            let batch = Self {
                sessions_dir,
                marker,
                sends: Arc::default(),
            };
            batch.send("fixture-earlier", 1);
            let cancelled = batch.send("fixture-cancelled", 2);
            batch.send("fixture-later", 3);
            batch.cancel(cancelled);
            batch
        }

        fn send(&self, message_id: &str, second: u32) -> i64 {
            let sent_at: DateTime<Utc> = Utc
                .with_ymd_and_hms(2026, 1, 2, 3, 4, second)
                .single()
                .expect("time should be valid");
            store::insert_watch_web_queued_prompt_from(
                self.sessions_dir.path(),
                "test-123",
                message_id,
                "Fixture request.",
                &[],
                None,
                sent_at,
            )
            .expect("queued prompt should be inserted")
        }

        fn cancel(&self, id: i64) -> bool {
            held_prompts::cancel_handed_over(self.sessions_dir.path(), "test-123", id)
                .expect("cancel should run")
        }

        fn sent_text(&self, message_id: &str) -> String {
            let content = formatdoc! {"
                Fixture request.
                <!-- armyknife-queued-prompt-id:{message_id} -->"};
            prefix_message(&self.marker, &content)
        }

        /// Submits a message as Claude Code does, with its own text around the sent one.
        fn submit(
            &self,
            message_id: &str,
            prompt_id: Option<&str>,
            delivers: bool,
        ) -> ProcessResult {
            let prompt = formatdoc! {"
                    Another Claude session sent a message:
                    {}

                    Fixture notice.",
                self.sent_text(message_id)
            };
            let input: HookInput = serde_json::from_value(serde_json::json!({
                "session_id": "test-123",
                "cwd": "/fixture/project",
                "prompt": prompt,
                "prompt_id": prompt_id,
            }))
            .expect("prompt input should be valid");
            let sends = self.sends.clone();
            let side_effects = SideEffects {
                prompt_resender: Some(Arc::new(move |session_id: &str, content: &str| {
                    sends
                        .lock()
                        .expect("sends should lock")
                        .push((session_id.to_owned(), content.to_owned()));
                    anyhow::ensure!(delivers, "fixture send failure");
                    Ok(())
                })),
                ..SideEffects::none()
            };
            super::super::process_hook_event_impl_with_env(
                HookEvent::UserPromptSubmit,
                input,
                self.sessions_dir.path(),
                &side_effects,
                None,
                EnvVars::default(),
            )
            .expect("UserPromptSubmit should be processed")
        }

        fn sends(&self) -> Vec<(String, String)> {
            self.sends.lock().expect("sends should lock").clone()
        }
    }

    #[rstest]
    #[case::starting_a_turn(
        "fixture-later",
        Some("fixture-turn-1"),
        Some("fixture-turn-2"),
        true,
        ProcessResult::PromptResent,
        1
    )]
    #[case::without_prompt_ids("fixture-later", None, None, true, ProcessResult::PromptResent, 1)]
    #[case::inside_the_running_turn(
        "fixture-later",
        Some("fixture-turn-1"),
        Some("fixture-turn-1"),
        true,
        ProcessResult::SessionSaved,
        0
    )]
    #[case::sending_fails(
        "fixture-later",
        Some("fixture-turn-1"),
        Some("fixture-turn-2"),
        false,
        ProcessResult::SessionSaved,
        1
    )]
    #[case::sent_before_the_cancelled_one(
        "fixture-earlier",
        Some("fixture-turn-1"),
        Some("fixture-turn-2"),
        true,
        ProcessResult::SessionSaved,
        0
    )]
    fn prompt_behind_a_cancelled_one_is_sent_again_once(
        #[case] message_id: &str,
        #[case] refused_under: Option<&str>,
        #[case] submitted_under: Option<&str>,
        #[case] delivers: bool,
        #[case] first: ProcessResult,
        #[case] send_count: usize,
    ) {
        let batch = Batch::new();
        batch.submit("fixture-cancelled", refused_under, delivers);

        let results = (
            batch.submit(message_id, submitted_under, delivers),
            // The copy that was sent again, or a repeat of the same prompt.
            batch.submit(message_id, submitted_under, delivers),
        );

        assert_eq!(
            (results, batch.sends()),
            (
                (first, ProcessResult::SessionSaved),
                vec![("test-123".to_owned(), batch.sent_text(message_id)); send_count],
            ),
        );
    }

    #[rstest]
    fn message_sent_again_can_still_be_cancelled() {
        let batch = Batch::new();
        let id = batch.send("fixture-last", 4);
        batch.submit("fixture-cancelled", Some("fixture-turn-1"), true);

        let resent = batch.submit("fixture-last", Some("fixture-turn-2"), true);
        let cancelled = batch.cancel(id);
        let submitted_again = batch.submit("fixture-last", Some("fixture-turn-3"), true);

        assert_eq!(
            (resent, cancelled, submitted_again),
            (
                ProcessResult::PromptResent,
                true,
                ProcessResult::PromptCancelled
            ),
        );
    }

    #[rstest]
    fn message_cancelled_before_it_is_sent_again_is_not_sent() {
        let batch = Batch::new();
        let id = batch.send("fixture-last", 4);
        batch.submit("fixture-cancelled", Some("fixture-turn-1"), true);
        batch.cancel(id);

        let result = batch.submit("fixture-last", Some("fixture-turn-2"), true);

        assert_eq!(
            (result, batch.sends()),
            (ProcessResult::PromptCancelled, Vec::new()),
        );
    }

    #[rstest]
    fn prompt_without_a_marker_does_not_open_the_store() {
        let directory = tempfile::TempDir::new().expect("directory should be created");
        let sessions_dir = directory.path().join("sessions");

        let refused = refuse_prompt(&sessions_dir, &prompt_input("first"), None);

        assert_eq!((refused, sessions_dir.exists()), (None, false));
    }

    #[rstest]
    fn prompt_passes_when_the_store_cannot_be_opened() {
        let not_a_directory = tempfile::NamedTempFile::new().expect("file should be created");
        let input = prompt_input(indoc! {"
            first
            <!-- armyknife-queued-prompt-id:fixture-message -->"});

        let refused = refuse_prompt(not_a_directory.path(), &input, None);

        assert_eq!(refused, None);
    }

    #[rstest]
    #[case::matching_launch_id_on_startup(Some("fixture-launch"), Some("startup"), true)]
    #[case::missing_launch_id(None, Some("startup"), false)]
    #[case::clear_does_not_claim(Some("fixture-launch"), Some("clear"), false)]
    fn session_start_claims_the_initial_prompt_only_for_a_startup_launch_id(
        #[case] launch_id: Option<&str>,
        #[case] source: Option<&str>,
        #[case] expected_claimed: bool,
    ) {
        let sessions_dir = tempfile::TempDir::new().expect("sessions directory should be created");
        let launch_session_id = store::watch_web_launch_session_id("fixture-launch");
        let session_id = "test-123";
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
        let input: HookInput = serde_json::from_value(serde_json::json!({
            "session_id": session_id,
            "cwd": "/fixture/project",
            "source": source,
        }))
        .expect("session-start input should be valid");

        super::super::process_hook_event_impl_with_env(
            HookEvent::SessionStart,
            input,
            sessions_dir.path(),
            &SideEffects::none(),
            None,
            EnvVars {
                session_launch_id: launch_id.map(str::to_string),
                ..EnvVars::default()
            },
        )
        .expect("SessionStart should save the session and claim the prompt");

        let expected_prompt = store::WatchWebQueuedPrompt {
            id: 1,
            message_id: Some(launch_session_id.clone()),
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
        };
        assert_eq!(
            (
                store::watch_web_queued_prompts_from(sessions_dir.path(), &launch_session_id)
                    .expect("unclaimed queued prompts should load"),
                store::watch_web_queued_prompts_from(sessions_dir.path(), session_id)
                    .expect("claimed queued prompts should load"),
            ),
            (
                (!expected_claimed)
                    .then_some(expected_prompt.clone())
                    .into_iter()
                    .collect::<Vec<_>>(),
                expected_claimed
                    .then_some(expected_prompt)
                    .into_iter()
                    .collect::<Vec<_>>(),
            ),
        );
    }
}
