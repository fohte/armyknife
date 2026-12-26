use std::collections::HashSet;
use std::fs::File;
use std::io::{BufRead, BufReader};

use anyhow::{Context, Result};

use crate::commands::agent::store::{WatchWebPromptHold, WatchWebQueuedPrompt};
use crate::commands::agent::types::Session;

use super::ChatItem;
use super::transcript_path::archived_codex_transcript_path;

/// Whether the session transcript shows that the agent received the message.
pub(in crate::commands::agent::watch_web) fn transcript_has_id_marker(
    session: &Session,
    message_id: &str,
) -> Result<bool> {
    let codex_home = crate::shared::dirs::codex_home_dir();
    let archived = archived_codex_transcript_path(
        session.engine,
        session.transcript_path.as_deref(),
        codex_home.as_deref(),
    )?;
    let Some(path) = archived.as_deref().or(session.transcript_path.as_deref()) else {
        return Ok(false);
    };
    let marker = super::queued_prompt::add_id_marker("", message_id);
    let marker = memchr::memmem::Finder::new(marker.as_bytes());
    let file = File::open(path).with_context(|| format!("open transcript {}", path.display()))?;
    for line in BufReader::new(file).split(b'\n') {
        if marker.find(&line?).is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn undelivered_prompt_ids(
    prompts: &[WatchWebQueuedPrompt],
    current_pid: Option<u32>,
    mut is_process_alive: impl FnMut(u32) -> bool,
) -> Vec<i64> {
    prompts
        .iter()
        .filter(|prompt| is_undelivered(prompt, current_pid, &mut is_process_alive))
        .map(|prompt| prompt.id)
        .collect()
}

pub(in crate::commands::agent::watch_web) fn is_undelivered(
    prompt: &WatchWebQueuedPrompt,
    current_pid: Option<u32>,
    is_process_alive: impl FnOnce(u32) -> bool,
) -> bool {
    !prompt.resolved
        && (prompt.hold == Some(WatchWebPromptHold::Undelivered)
            || prompt.receiver_pid.is_some_and(|receiver_pid| {
                !is_process_alive(receiver_pid) || current_pid != Some(receiver_pid)
            }))
}

pub(super) fn apply_to_messages(
    messages: &mut [ChatItem],
    prompts: &[WatchWebQueuedPrompt],
    undelivered_prompt_ids: &[i64],
    resolved_prompt_ids: &[i64],
) {
    let resolved_prompt_ids = resolved_prompt_ids.iter().copied().collect::<HashSet<_>>();
    let undelivered_message_ids = prompts
        .iter()
        .filter(|prompt| {
            undelivered_prompt_ids.contains(&prompt.id) && !resolved_prompt_ids.contains(&prompt.id)
        })
        .filter_map(|prompt| prompt.message_id.as_deref())
        .collect::<HashSet<_>>();
    for message in messages {
        if let ChatItem::QueuedUser {
            queued_prompt_id,
            undelivered,
            ..
        } = message
        {
            *undelivered = queued_prompt_id
                .as_deref()
                .is_some_and(|message_id| undelivered_message_ids.contains(message_id));
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use rstest::{fixture, rstest};

    use super::apply_to_messages;
    use crate::commands::agent::store::{WatchWebQueuedAttachment, WatchWebQueuedPrompt};
    use crate::commands::agent::watch_web::messages::{ChatItem, UserContentPart};

    fn queued_user(prompt: &WatchWebQueuedPrompt) -> ChatItem {
        ChatItem::QueuedUser {
            content: vec![UserContentPart::Text {
                text: prompt.content.clone(),
            }],
            queued_prompt_id: prompt.message_id.clone(),
            undelivered: false,
            when_idle: false,
            turn_failed: false,
            from: None,
            timestamp: None,
        }
    }

    #[fixture]
    fn prompt() -> WatchWebQueuedPrompt {
        WatchWebQueuedPrompt {
            id: 1,
            message_id: Some("fixture-message-id".to_owned()),
            content: "Continue the fixture task.".to_owned(),
            action_event_kind: None,
            action_event_data: None,
            attachments: Vec::<WatchWebQueuedAttachment>::new(),
            resolved: false,
            receiver_pid: Some(4242),
            sent_at: Utc::now(),
            hold: None,
        }
    }

    #[rstest]
    #[case::receiver_exited(None, false, true)]
    #[case::current_process_changed(Some(9001), true, true)]
    fn marks_an_unresolved_prompt_undelivered_when_its_receiver_exited(
        prompt: WatchWebQueuedPrompt,
        #[case] current_pid: Option<u32>,
        #[case] process_alive: bool,
        #[case] expected: bool,
    ) {
        let mut messages = [queued_user(&prompt)];
        let undelivered_prompt_ids =
            super::undelivered_prompt_ids(std::slice::from_ref(&prompt), current_pid, |_| {
                process_alive
            });
        apply_to_messages(
            &mut messages,
            std::slice::from_ref(&prompt),
            &undelivered_prompt_ids,
            &[],
        );

        assert_eq!(
            messages,
            [ChatItem::QueuedUser {
                content: vec![UserContentPart::Text {
                    text: "Continue the fixture task.".to_owned(),
                }],
                queued_prompt_id: Some("fixture-message-id".to_owned()),
                undelivered: expected,
                when_idle: false,
                turn_failed: false,
                from: None,
                timestamp: None,
            }],
        );
    }

    #[rstest]
    fn keeps_a_prompt_queued_while_its_receiver_is_alive(prompt: WatchWebQueuedPrompt) {
        let mut messages = [queued_user(&prompt)];
        let undelivered_prompt_ids =
            super::undelivered_prompt_ids(std::slice::from_ref(&prompt), Some(4242), |_| true);
        apply_to_messages(
            &mut messages,
            std::slice::from_ref(&prompt),
            &undelivered_prompt_ids,
            &[],
        );

        assert_eq!(
            messages,
            [ChatItem::QueuedUser {
                content: vec![UserContentPart::Text {
                    text: "Continue the fixture task.".to_owned(),
                }],
                queued_prompt_id: Some("fixture-message-id".to_owned()),
                undelivered: false,
                when_idle: false,
                turn_failed: false,
                from: None,
                timestamp: None,
            }],
        );
    }
}
