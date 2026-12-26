use std::path::Path;

use anyhow::{Context, Result};
use chrono::{DateTime, TimeDelta, Utc};

use super::ProcessResult;
use super::side_effects::PromptResender;
use crate::commands::agent::peer_message::{ANSWER_WAITING_MESSAGES, is_answer_waiting_messages};
use crate::commands::agent::store::{self, held_prompts};
use crate::commands::agent::types::{Engine, HookInput, Session};
use crate::commands::agent::watch_web::{add_queued_prompt_marker, queued_prompt_id};

/// A prompt that passed longer than this before a refusal belongs to an earlier batch. Short, as a
/// prompt read inside a running turn can be followed by a new batch within seconds.
const PASSED_WINDOW: TimeDelta = TimeDelta::seconds(1);
/// A prompt that passes longer than this after a refusal belongs to a later batch. Generous, for
/// hooks that run slowly.
const REFUSAL_WINDOW: TimeDelta = TimeDelta::seconds(5);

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
            if let Err(error) = record_refusal(sessions_dir, input, message_id) {
                tracing::warn!(
                    event = "agent.hook.watch_web_prompt_refusal_record_failed",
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

/// Remembers a refusal that may leave the rest of its batch without a turn. That is not so when a
/// prompt just passed: the turn it starts covers the rest.
fn record_refusal(sessions_dir: &Path, input: &HookInput, message_id: &str) -> Result<()> {
    let session_id = &input.session_id;
    let now = Utc::now();
    if held_prompts::last_passed_prompt_at(sessions_dir, session_id)?
        .is_some_and(|at| just_passed(at, now))
    {
        return Ok(());
    }
    let prompt_id = input.prompt_id.as_deref().unwrap_or_default();
    held_prompts::record_refusal(sessions_dir, session_id, message_id, prompt_id, now)
}

fn just_passed(passed_at: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    now - passed_at <= PASSED_WINDOW
}

/// Asks the agent to answer the prompts that reached it without a turn because a cancelled one
/// was refused ahead of them. Call it for every prompt that passes.
///
/// A prompt with a marker is sent again by itself (see [`send_again`]).
pub(super) fn answer_waiting_messages(
    sessions_dir: &Path,
    input: &HookInput,
    resender: Option<&PromptResender>,
) {
    if input.engine != Engine::Claude {
        return;
    }
    let send = || -> Result<()> {
        let session_id = &input.session_id;
        let now = Utc::now();
        let refusals = held_prompts::record_passed_prompt(sessions_dir, session_id, now)?;
        let prompt = input.prompt.as_deref().unwrap_or_default();
        if is_answer_waiting_messages(prompt)
            || prompt.lines().any(|line| queued_prompt_id(line).is_some())
        {
            return Ok(());
        }
        // Under the same `prompt_id` the running turn reads on by itself.
        let left_without_turn = refusals.iter().any(|(at, refused_under)| {
            now - *at <= REFUSAL_WINDOW
                && input.prompt_id.as_deref() != Some(refused_under.as_str())
        });
        if left_without_turn {
            let resender = resender.context("no way to send the message")?;
            resender(session_id, ANSWER_WAITING_MESSAGES)?;
        }
        Ok(())
    };
    if let Err(error) = send() {
        tracing::warn!(
            event = "agent.hook.watch_web_answer_request_failed",
            session = %input.session_id,
            error = %error,
        );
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
    use std::sync::{Arc, Mutex};

    use chrono::{DateTime, TimeDelta, TimeZone, Utc};
    use indoc::{formatdoc, indoc};
    use rstest::rstest;

    use super::super::ProcessResult;
    use super::super::side_effects::SideEffects;
    use super::{just_passed, refuse_prompt};
    use crate::commands::agent::peer_message::ANSWER_WAITING_MESSAGES;
    use crate::commands::agent::store::{self, held_prompts};
    use crate::commands::agent::types::{AgentStatus, HookEvent, HookInput};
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
            self.submit_prompt(&prompt, prompt_id, delivers)
        }

        fn submit_prompt(
            &self,
            prompt: &str,
            prompt_id: Option<&str>,
            delivers: bool,
        ) -> ProcessResult {
            self.submit_from(None, prompt, prompt_id, delivers)
        }

        fn submit_from(
            &self,
            agent_id: Option<&str>,
            prompt: &str,
            prompt_id: Option<&str>,
            delivers: bool,
        ) -> ProcessResult {
            let input: HookInput = serde_json::from_value(serde_json::json!({
                "session_id": "test-123",
                "cwd": "/fixture/project",
                "prompt": prompt,
                "prompt_id": prompt_id,
                "agent_id": agent_id,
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

    /// A prompt as Claude Code hands it to the hook, under the `prompt_id` of the given turn.
    #[derive(Clone, Copy)]
    enum Submitted {
        /// A message cancelled in watch-web.
        Cancelled(Option<&'static str>),
        /// A prompt without a marker, such as an answer to a proposal.
        Unmarked(Option<&'static str>),
        /// A prompt of a subagent.
        Subagent(Option<&'static str>),
        /// A notification from another session.
        Notified(Option<&'static str>),
        /// A watch-web message that still waits.
        Marked(Option<&'static str>),
        /// The request for replies itself.
        Request(Option<&'static str>),
    }

    fn submit_all(batch: &Batch, prompts: &[Submitted], delivers: bool) {
        for (index, prompt) in prompts.iter().enumerate() {
            let second = 10 + u32::try_from(index).expect("index should fit");
            match *prompt {
                Submitted::Cancelled(prompt_id) => {
                    let message_id = format!("fixture-cancelled-{index}");
                    let id = batch.send(&message_id, second);
                    batch.cancel(id);
                    batch.submit(&message_id, prompt_id, delivers);
                }
                Submitted::Unmarked(prompt_id) => {
                    batch.submit_prompt("Fixture answer.", prompt_id, delivers);
                }
                Submitted::Subagent(prompt_id) => {
                    let agent_id = Some("fixture-subagent");
                    batch.submit_from(agent_id, "Fixture task.", prompt_id, delivers);
                }
                Submitted::Notified(prompt_id) => {
                    batch.submit_prompt(NOTIFICATION, prompt_id, delivers);
                }
                Submitted::Marked(prompt_id) => {
                    let message_id = format!("fixture-waiting-{index}");
                    batch.send(&message_id, second);
                    batch.submit(&message_id, prompt_id, delivers);
                }
                Submitted::Request(prompt_id) => {
                    batch.submit_prompt(ANSWER_WAITING_MESSAGES, prompt_id, delivers);
                }
            }
            // Not after a cancelled prompt: recording a pass also drops its refusal.
            if !matches!(prompt, Submitted::Cancelled(_)) {
                keep_passed_prompt_recent(batch);
            }
        }
    }

    /// Moves a recorded pass into the future, so that a slow test cannot leave `PASSED_WINDOW`.
    fn keep_passed_prompt_recent(batch: &Batch) {
        let dir = batch.sessions_dir.path();
        if held_prompts::last_passed_prompt_at(dir, "test-123")
            .expect("passed prompt should load")
            .is_some()
        {
            held_prompts::record_passed_prompt(dir, "test-123", Utc::now() + TimeDelta::hours(1))
                .expect("passed prompt should be recorded");
        }
    }

    fn requests(count: usize) -> Vec<(String, String)> {
        vec![("test-123".to_owned(), ANSWER_WAITING_MESSAGES.to_owned()); count]
    }

    use Submitted::{Cancelled, Marked, Notified, Request, Subagent, Unmarked};

    const TURN_1: Option<&str> = Some("fixture-turn-1");
    const TURN_2: Option<&str> = Some("fixture-turn-2");
    const TURN_3: Option<&str> = Some("fixture-turn-3");

    /// A notification from another session, which leaves `last_prompted_at` alone.
    const NOTIFICATION: &str = indoc! {"
        <peer-message>
        - From session_id: fixture-peer

        Fixture notice.
        </peer-message>"};

    #[rstest]
    // A turn that ends or is interrupted hands over the whole batch, each under its own ID.
    #[case::starting_a_turn(&[Cancelled(TURN_1), Unmarked(TURN_2), Unmarked(TURN_3)], 1)]
    #[case::without_prompt_ids(&[Cancelled(None), Unmarked(None)], 1)]
    #[case::inside_the_running_turn(&[Cancelled(TURN_1), Unmarked(TURN_1), Unmarked(TURN_1)], 0)]
    #[case::cancelled_at_both_ends(&[Cancelled(TURN_1), Unmarked(TURN_2), Cancelled(TURN_3)], 1)]
    #[case::cancelled_twice_in_a_row(&[Cancelled(TURN_1), Cancelled(TURN_2), Unmarked(TURN_3)], 1)]
    #[case::behind_a_prompt_that_passed(
        &[Unmarked(TURN_1), Cancelled(TURN_2), Unmarked(TURN_3)],
        0
    )]
    #[case::behind_a_notification_that_passed(
        &[Notified(TURN_1), Cancelled(TURN_2), Unmarked(TURN_3)],
        0
    )]
    #[case::behind_a_prompt_of_a_subagent(
        &[Subagent(TURN_1), Cancelled(TURN_2), Unmarked(TURN_3)],
        1
    )]
    #[case::a_marked_prompt_passes_first(
        &[Cancelled(TURN_1), Marked(TURN_1), Unmarked(TURN_2)],
        0
    )]
    #[case::the_request_itself(&[Cancelled(TURN_1), Request(TURN_2), Unmarked(TURN_3)], 0)]
    fn prompt_without_a_marker_behind_a_cancelled_one_asks_for_replies_once(
        #[case] prompts: &[Submitted],
        #[case] expected: usize,
    ) {
        let batch = Batch::new();

        submit_all(&batch, prompts, true);

        assert_eq!(batch.sends(), requests(expected));
    }

    #[rstest]
    fn failing_to_ask_for_replies_lets_the_prompt_pass() {
        let batch = Batch::new();
        batch.submit("fixture-cancelled", TURN_1, false);

        let results = (
            batch.submit_prompt("Fixture answer.", TURN_2, false),
            batch.submit_prompt("Fixture answer.", TURN_3, false),
        );

        assert_eq!(
            (results, batch.sends()),
            (
                (ProcessResult::SessionSaved, ProcessResult::SessionSaved),
                requests(1),
            ),
        );
    }

    #[rstest]
    #[case::at_once(TimeDelta::zero(), true)]
    #[case::at_the_end_of_the_window(TimeDelta::seconds(1), true)]
    #[case::just_after_the_window(TimeDelta::milliseconds(1001), false)]
    fn prompt_counts_as_just_passed_within_the_window(
        #[case] age: TimeDelta,
        #[case] expected: bool,
    ) {
        let passed_at = Utc
            .with_ymd_and_hms(2026, 1, 2, 3, 4, 5)
            .single()
            .expect("time should be valid");

        assert_eq!(just_passed(passed_at, passed_at + age), expected);
    }

    #[rstest]
    #[case::recent(TimeDelta::seconds(2), 1)]
    #[case::old(TimeDelta::seconds(6), 0)]
    fn only_a_recent_refusal_asks_for_replies(#[case] age: TimeDelta, #[case] expected: usize) {
        let batch = Batch::new();
        held_prompts::record_refusal(
            batch.sessions_dir.path(),
            "test-123",
            "fixture-cancelled",
            "fixture-turn-1",
            Utc::now() - age,
        )
        .expect("refusal should be recorded");

        batch.submit_prompt("Fixture answer.", TURN_2, true);

        assert_eq!(batch.sends(), requests(expected));
    }

    #[rstest]
    fn prompt_that_passed_seconds_before_does_not_cover_a_refusal() {
        let batch = Batch::new();
        batch.submit_prompt("Fixture answer.", TURN_1, true);
        held_prompts::record_passed_prompt(
            batch.sessions_dir.path(),
            "test-123",
            Utc::now() - TimeDelta::seconds(3),
        )
        .expect("passed prompt should be recorded");

        submit_all(&batch, &[Cancelled(TURN_2), Unmarked(TURN_3)], true);

        assert_eq!(batch.sends(), requests(1));
    }

    #[rstest]
    fn deleting_a_session_forgets_when_its_prompt_passed() {
        let batch = Batch::new();
        batch.submit_prompt("Fixture answer.", TURN_1, true);
        let dir = batch.sessions_dir.path();
        let passed = || {
            held_prompts::last_passed_prompt_at(dir, "test-123")
                .expect("passed prompt should load")
                .is_some()
        };
        let before = passed();

        store::delete_session_from_with_storage(dir, "test-123", None)
            .expect("session should be deleted");

        assert_eq!((before, passed()), (true, false));
    }

    #[rstest]
    fn request_for_replies_leaves_the_session_as_a_peer_message_does() {
        let batch = Batch::new();
        batch.submit_prompt("Fixture answer.", TURN_1, true);
        let status = AgentStatus {
            kind: "work_finished".to_string(),
            note: "Example completion.".to_string(),
            set_at: None,
            wait: None,
        };
        let prompted_at = Utc
            .with_ymd_and_hms(2026, 1, 2, 3, 4, 5)
            .single()
            .expect("time should be valid");
        store::update_session_in(batch.sessions_dir.path(), "test-123", |session| {
            session.agent_status = Some(status.clone());
            session.last_prompted_at = Some(prompted_at);
            true
        })
        .expect("session should be updated");

        batch.submit_prompt(ANSWER_WAITING_MESSAGES, TURN_2, true);

        let session = store::load_session_from(batch.sessions_dir.path(), "test-123")
            .expect("session should load")
            .expect("session should exist");
        assert_eq!(
            (session.agent_status, session.last_prompted_at),
            (Some(status), Some(prompted_at)),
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
