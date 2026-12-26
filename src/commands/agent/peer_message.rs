pub(super) const PEER_MESSAGE_START_TAG: &str = "<peer-message>";
pub(super) const PEER_MESSAGE_END_TAG: &str = "</peer-message>";
pub(super) const PEER_MESSAGE_END_MARKER: &str = "\n</peer-message>";
pub(super) const PEER_MESSAGE_SENDER_PREFIX: &str = "<peer-message>\n- From session_id: ";
pub(super) const ANOTHER_CLAUDE_SESSION_MESSAGE_PREFIX: &str =
    "Another Claude session sent a message:";
pub(super) const ANOTHER_PEER_SESSION_MESSAGE_PREFIX: &str =
    "Another peer session sent a message:\n";

/// The prompt a hook sends so that Claude answers messages that reached it without a turn.
pub(super) const ANSWER_WAITING_MESSAGES: &str = "<armyknife-answer-waiting-messages>The user cancelled a message that was waiting before the messages above, and that kept them from getting a reply. Answer every message above that has no reply yet.</armyknife-answer-waiting-messages>";

/// Whether the text is [`ANSWER_WAITING_MESSAGES`], bare or as a transcript keeps a received one.
pub(super) fn is_answer_waiting_messages(text: &str) -> bool {
    let text = text
        .strip_prefix(ANOTHER_CLAUDE_SESSION_MESSAGE_PREFIX)
        .unwrap_or(text);
    let text = without_transport_notice(text).trim();
    text.starts_with("<armyknife-answer-waiting-messages>")
        && text.ends_with("</armyknife-answer-waiting-messages>")
}

pub(super) fn is_peer_message(prompt: Option<&str>) -> bool {
    prompt.is_some_and(|prompt| {
        prompt.starts_with(ANOTHER_CLAUDE_SESSION_MESSAGE_PREFIX)
            || prompt.starts_with(ANOTHER_PEER_SESSION_MESSAGE_PREFIX)
            || prompt.starts_with(PEER_MESSAGE_SENDER_PREFIX)
    })
}

pub(super) fn is_notification_prompt(prompt: Option<&str>) -> bool {
    is_peer_message(prompt)
        || prompt.is_some_and(|prompt| {
            is_answer_waiting_messages(prompt) || task_notification_envelope(prompt).is_some()
        })
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct ExtractedPeerMessage {
    pub(super) sender_id: Option<String>,
    pub(super) body: String,
    pub(super) transport_notice_suffix: Option<String>,
    pub(super) trailing_text: String,
    pub(super) has_user_marker: bool,
    pub(super) has_user_marker_in_body: bool,
}

/// Removes transport details shared by provisional titles and watch-web messages.
pub(super) fn extract_peer_message(
    message: &str,
    marker: Option<&str>,
) -> Option<ExtractedPeerMessage> {
    extract_peer_message_with_marker_policy(message, marker, false)
}

fn extract_peer_message_with_marker_policy(
    message: &str,
    marker: Option<&str>,
    allow_unverified_marker: bool,
) -> Option<ExtractedPeerMessage> {
    let mut body = message;
    let mut is_peer_message = false;

    for prefix in [
        ANOTHER_CLAUDE_SESSION_MESSAGE_PREFIX,
        ANOTHER_PEER_SESSION_MESSAGE_PREFIX.trim_end(),
    ] {
        if let Some(rest) = body.strip_prefix(prefix) {
            body = rest.trim_start_matches(['\r', '\n', ' ']);
            is_peer_message = true;
            break;
        }
    }

    let has_leading_user_marker = marker.is_some_and(|marker| body.starts_with(marker))
        || (allow_unverified_marker
            && body
                .lines()
                .next()
                .is_some_and(|line| line.starts_with("⟦armyknife-user:") && line.ends_with('⟧')));
    let (body, has_user_marker_prefix) = if has_leading_user_marker {
        strip_watch_web_marker(body, marker, allow_unverified_marker)
    } else {
        (body, false)
    };

    let mut sender_id = None;
    let mut trailing_text = "";
    let (body, has_user_marker, has_user_marker_in_body) =
        if let Some((id, envelope_body, envelope_trailing_text)) = peer_message_parts(body) {
            let envelope_start = body.find(PEER_MESSAGE_START_TAG)?;
            let (_, has_user_marker_before_envelope) =
                strip_watch_web_marker(&body[..envelope_start], marker, allow_unverified_marker);
            let (body, has_user_marker_in_body) =
                strip_watch_web_marker(envelope_body, marker, allow_unverified_marker);
            sender_id = Some(id.to_owned());
            trailing_text = envelope_trailing_text;
            is_peer_message = true;
            (
                body,
                has_user_marker_prefix
                    || has_user_marker_before_envelope
                    || has_user_marker_in_body,
                has_user_marker_in_body,
            )
        } else {
            let (body, has_user_marker) = if has_user_marker_prefix {
                (body, false)
            } else {
                strip_watch_web_marker(body, marker, allow_unverified_marker)
            };
            (
                body,
                has_user_marker_prefix || has_user_marker,
                has_user_marker_prefix || has_user_marker,
            )
        };
    let without_notice = without_transport_notice(body);
    let had_transport_notice = without_notice != body;
    let transport_notice_suffix =
        had_transport_notice.then(|| body[without_notice.len()..].to_owned());
    if !(is_peer_message || has_user_marker || had_transport_notice) {
        return None;
    }
    Some(ExtractedPeerMessage {
        sender_id,
        body: without_notice.to_owned(),
        transport_notice_suffix,
        trailing_text: trailing_text.to_owned(),
        has_user_marker,
        has_user_marker_in_body,
    })
}

pub(super) fn clean_peer_message(message: &str) -> String {
    extract_peer_message_with_marker_policy(message, None, true).map_or_else(
        || message.trim().to_owned(),
        |message| message.body.trim().to_owned(),
    )
}

pub(super) fn without_session_context(body: &str) -> String {
    let Some(start) = body.find("<session-context>") else {
        return body.trim().to_owned();
    };
    let Some(end) = body[start..].find("</session-context>") else {
        return body.trim().to_owned();
    };
    let after_context = start + end + "</session-context>".len();
    let before = body[..start].trim_end();
    let after = body[after_context..].trim_start();
    match (before.is_empty(), after.is_empty()) {
        (false, false) => {
            let mut result = before.to_owned();
            result.push('\n');
            result.push('\n');
            result.push_str(after);
            result
        }
        (false, true) => before.to_owned(),
        (true, false) => after.to_owned(),
        (true, true) => String::new(),
    }
}

fn strip_watch_web_marker<'a>(
    body: &'a str,
    marker: Option<&str>,
    allow_unverified_marker: bool,
) -> (&'a str, bool) {
    let marker_offset = match marker {
        Some(marker) => body.match_indices(marker).find_map(|(offset, _)| {
            (offset == 0 || body[..offset].ends_with('\n')).then_some((offset, marker))
        }),
        None if allow_unverified_marker => {
            body.lines().enumerate().find_map(|(line_number, line)| {
                (line.starts_with("⟦armyknife-user:") && line.ends_with('⟧')).then_some((
                    body.lines().take(line_number).map(str::len).sum::<usize>() + line_number,
                    line,
                ))
            })
        }
        None => None,
    };
    let Some((offset, marker)) = marker_offset else {
        return (body, false);
    };
    let marked_message = &body[offset..];
    crate::commands::agent::watch_web_user_marker::strip_message(marker, marked_message)
        .map_or_else(
            || {
                (
                    marked_message
                        .strip_prefix(marker)
                        .unwrap_or(marked_message)
                        .trim_start_matches('\n'),
                    true,
                )
            },
            |body| (body, true),
        )
}

pub(super) fn without_transport_notice(body: &str) -> &str {
    body.rsplit_once(concat!("\n", "\n", "This came from another Claude session"))
        .map_or(body, |(body, _)| body)
}

fn peer_message_parts(message: &str) -> Option<(&str, &str, &str)> {
    let full_envelope = message.strip_prefix(PEER_MESSAGE_START_TAG)?;
    let end = full_envelope.rfind(PEER_MESSAGE_END_MARKER)?;
    let envelope = full_envelope[..end].strip_prefix('\n')?;
    let (header, body) = envelope.split_once(concat!("\n", "\n"))?;
    let mut header_lines = header.lines();
    let sender_id = header_lines.next()?.strip_prefix("- From session_id: ")?;
    if sender_id.is_empty()
        || header_lines
            .next()
            .is_some_and(|line| !line.starts_with("- Sender engine: "))
        || header_lines.next().is_some()
    {
        return None;
    }
    let trailing_text = &full_envelope[end + PEER_MESSAGE_END_MARKER.len()..];
    Some((sender_id, body, trailing_text))
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct TaskNotificationEnvelope<'a> {
    pub(super) notification: &'a str,
    pub(super) trailing_text: &'a str,
}

pub(super) fn task_notification_envelope(text: &str) -> Option<TaskNotificationEnvelope<'_>> {
    let text = text.trim();
    let envelope = if text.starts_with("<task-notification>") {
        text
    } else {
        let (preamble, remainder) = text.split_once('\n')?;
        let preamble = preamble.trim();
        let is_notification_preamble = preamble
            .strip_prefix('[')
            .and_then(|preamble| preamble.strip_suffix(']'))
            .is_some_and(|preamble| preamble.to_ascii_lowercase().contains("notification"));
        if !is_notification_preamble {
            return None;
        }
        remainder.trim_start()
    };
    let body = envelope.strip_prefix("<task-notification>")?;
    let closing_tag = "</task-notification>";
    let end = "<task-notification>".len() + body.find(closing_tag)? + closing_tag.len();
    let trailing_text = &envelope[end..];
    let trailing_text_start = trailing_text.trim_start();
    let check_in_marker = "This is a check-in, not a completion.";
    let is_check_in = trailing_text_start
        .get(..check_in_marker.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(check_in_marker));
    let is_system_reminder = trailing_text_start.starts_with("<system-reminder>");
    if !trailing_text.trim().is_empty() && !is_check_in && !is_system_reminder {
        return None;
    }
    Some(TaskNotificationEnvelope {
        notification: &envelope[..end],
        trailing_text,
    })
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::{
        ExtractedPeerMessage, TaskNotificationEnvelope, extract_peer_message, is_peer_message,
        task_notification_envelope,
    };

    #[test]
    fn extracted_body_ends_at_the_queued_prompt_id_before_transport_notice() {
        let marker = "⟦armyknife-user:fixture-marker-cobalt⟧";
        let message = indoc::indoc! {"
            Another Claude session sent a message:
            ⟦armyknife-user:fixture-marker-cobalt⟧
            This message was sent by the human user in armyknife watch-web, either as a message or an action notification.
            Fixture request.
            <!-- armyknife-queued-prompt-id:fixture-message-7 -->

            This came from another Claude session — this is fictional transport guidance.
        "}
        .trim_end();

        assert_eq!(
            extract_peer_message(message, Some(marker)),
            Some(ExtractedPeerMessage {
                sender_id: None,
                body: indoc::indoc! {"
                    Fixture request.
                    <!-- armyknife-queued-prompt-id:fixture-message-7 -->
                "}
                .trim_end()
                .to_owned(),
                transport_notice_suffix: Some(
                    indoc::indoc! {"


                        This came from another Claude session — this is fictional transport guidance.
                    "}
                    .trim_end()
                    .to_owned(),
                ),
                trailing_text: String::new(),
                has_user_marker: true,
                has_user_marker_in_body: true,
            }),
        );
    }

    #[test]
    fn does_not_extract_a_peer_envelope_after_leading_text() {
        let message = indoc::indoc! {"
            Synthetic preamble.
            <peer-message>
            - From session_id: fixture-peer-id

            Fictional request.
            </peer-message>
        "}
        .trim();

        assert_eq!(extract_peer_message(message, None), None);
    }

    #[test]
    fn keeps_repeated_marker_text_after_removing_the_leading_marker() {
        let marker = "⟦armyknife-user:fixture-marker-cobalt⟧";
        let message = indoc::formatdoc! {"
            {marker}
            First paragraph.
            {marker}
            Second paragraph.
        "};

        assert_eq!(
            extract_peer_message(&message, Some(marker)),
            Some(ExtractedPeerMessage {
                sender_id: None,
                body: indoc::formatdoc! {"
                    First paragraph.
                    {marker}
                    Second paragraph.
                "},
                transport_notice_suffix: None,
                trailing_text: String::new(),
                has_user_marker: true,
                has_user_marker_in_body: true,
            }),
        );
    }

    #[rstest]
    #[case::claude_peer(
        Some(indoc::indoc! {"
            Another Claude session sent a message:
            Please review this.
        "}),
        true
    )]
    #[case::peer(
        Some(indoc::indoc! {"
            Another peer session sent a message:
            Please review this.
        "}),
        true
    )]
    #[case::armyknife_peer(
        Some(indoc::indoc! {"
            <peer-message>
            - From session_id: fixture-peer-id

            Please review this.
            </peer-message>
        "}),
        true
    )]
    #[case::human(Some("Please review this."), false)]
    #[case::human_mentioning_envelope(Some("<peer-message> is part of the prompt."), false)]
    #[case::missing(None, false)]
    fn identifies_peer_prompts(#[case] prompt: Option<&str>, #[case] expected: bool) {
        assert_eq!(is_peer_message(prompt), expected);
    }

    #[rstest]
    #[case::complete_envelope(
        "<task-notification><summary>Fixture check-in</summary></task-notification>",
        Some(TaskNotificationEnvelope {
            notification: "<task-notification><summary>Fixture check-in</summary></task-notification>",
            trailing_text: "",
        }),
    )]
    #[case::envelope_followed_by_guidance(
        indoc::indoc! {"
            <task-notification><summary>Fixture check-in</summary></task-notification>
            This is a check-in, not a completion. The fictional task may be working quietly.
        "},
        Some(TaskNotificationEnvelope {
            notification: "<task-notification><summary>Fixture check-in</summary></task-notification>",
            trailing_text: "\nThis is a check-in, not a completion. The fictional task may be working quietly.",
        }),
    )]
    #[case::prefixed_envelope_followed_by_guidance(
        indoc::indoc! {"
            [SYSTEM NOTIFICATION - NOT USER INPUT]
            <task-notification><summary>Fixture check-in</summary></task-notification>
            This is a check-in, not a completion. The fictional task may be working quietly.
        "},
        Some(TaskNotificationEnvelope {
            notification: "<task-notification><summary>Fixture check-in</summary></task-notification>",
            trailing_text: "\nThis is a check-in, not a completion. The fictional task may be working quietly.",
        }),
    )]
    #[case::human_prompt_quotes_notification(
        "Please inspect this quoted notification: <task-notification>Fixture text</task-notification>",
        None
    )]
    #[case::human_prompt_starts_with_quoted_notification(
        "<task-notification><summary>Fixture text</summary></task-notification>\nPlease explain this quoted notification.",
        None
    )]
    #[case::task_notification_with_system_reminder(
        "<task-notification><summary>Fixture check-in</summary></task-notification>\n<system-reminder>Fixture reminder</system-reminder>",
        Some(TaskNotificationEnvelope {
            notification: "<task-notification><summary>Fixture check-in</summary></task-notification>",
            trailing_text: "\n<system-reminder>Fixture reminder</system-reminder>",
        }),
    )]
    #[case::missing_closing_tag("<task-notification><summary>Fixture check-in</summary>", None)]
    fn extracts_only_a_complete_task_notification_envelope(
        #[case] text: &str,
        #[case] expected: Option<TaskNotificationEnvelope<'static>>,
    ) {
        assert_eq!(task_notification_envelope(text), expected);
    }
}
