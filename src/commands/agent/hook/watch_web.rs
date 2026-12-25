use std::path::Path;

use crate::commands::agent::store::{self, held_prompts};
use crate::commands::agent::types::{Engine, HookInput, Session};
use crate::commands::agent::watch_web::queued_prompt_id;

/// Records that Claude Code is reading a watch-web message. `true` when it was cancelled first.
///
/// Fails open: the message then reaches the agent like any other.
pub(super) fn mark_read_and_check_cancelled(sessions_dir: &Path, input: &HookInput) -> bool {
    if input.engine != Engine::Claude || input.agent_id.is_some() {
        return false;
    }
    // The marker ends the sent text, but a launch prompt has more lines after it.
    let Some(message_id) = input
        .prompt
        .as_deref()
        .and_then(|prompt| prompt.lines().rev().find_map(queued_prompt_id))
    else {
        return false;
    };
    match held_prompts::mark_read(sessions_dir, &input.session_id, message_id) {
        Ok(read) => !read,
        Err(error) => {
            tracing::warn!(
                event = "agent.hook.watch_web_prompt_read_record_failed",
                session = %input.session_id,
                error = %error,
            );
            false
        }
    }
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
    use chrono::{TimeZone, Utc};
    use indoc::indoc;
    use rstest::rstest;

    use super::super::ProcessResult;
    use super::super::side_effects::SideEffects;
    use super::mark_read_and_check_cancelled;
    use crate::commands::agent::store::{self, held_prompts};
    use crate::commands::agent::types::{HookEvent, HookInput};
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

    #[rstest]
    fn prompt_without_a_marker_does_not_open_the_store() {
        let directory = tempfile::TempDir::new().expect("directory should be created");
        let sessions_dir = directory.path().join("sessions");

        let cancelled = mark_read_and_check_cancelled(&sessions_dir, &prompt_input("first"));

        assert_eq!((cancelled, sessions_dir.exists()), (false, false));
    }

    #[rstest]
    fn prompt_passes_when_the_store_cannot_be_opened() {
        let not_a_directory = tempfile::NamedTempFile::new().expect("file should be created");
        let input = prompt_input(indoc! {"
            first
            <!-- armyknife-queued-prompt-id:fixture-message -->"});

        let cancelled = mark_read_and_check_cancelled(not_a_directory.path(), &input);

        assert!(!cancelled);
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
