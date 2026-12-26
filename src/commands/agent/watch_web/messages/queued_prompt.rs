use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};

use super::{ChatItem, EventKind, UserContentPart};
use crate::commands::agent::store::{
    WatchWebPromptEventData, WatchWebPromptHold, WatchWebQueuedAttachment, WatchWebQueuedPrompt,
};

const ID_MARKER_PREFIX: &str = "<!-- armyknife-queued-prompt-id:";
const ID_MARKER_SUFFIX: &str = " -->";

/// What the hook says when it refuses a message that it has sent again. Claude Code records it.
pub(in crate::commands::agent) const RESEND_NOTICE: &str =
    "watch-web sent this message again so that Claude answers it.";

pub(in crate::commands::agent) fn add_id_marker(content: &str, message_id: &str) -> String {
    let marker = format!("{ID_MARKER_PREFIX}{message_id}{ID_MARKER_SUFFIX}");
    if content.is_empty() {
        marker
    } else {
        format!("{content}\n{marker}")
    }
}

pub(in crate::commands::agent) fn id_from_content(content: &str) -> Option<&str> {
    let content = content.trim_end();
    let marker_start = content.rfind(ID_MARKER_PREFIX)?;
    let marker = &content[marker_start..];
    let message_id = marker
        .strip_prefix(ID_MARKER_PREFIX)?
        .strip_suffix(ID_MARKER_SUFFIX)?;
    (!message_id.is_empty()).then_some(message_id)
}

/// Whether the text carries the marker of a cancelled message.
pub(super) fn names_cancelled(text: &str, prompts: &[WatchWebQueuedPrompt]) -> bool {
    prompts
        .iter()
        .filter(|prompt| prompt.hold == Some(WatchWebPromptHold::Cancelled))
        .filter_map(|prompt| prompt.message_id.as_deref())
        .any(|message_id| text.contains(&add_id_marker("", message_id)))
}

fn remove_id_marker(content: &mut String) -> Option<String> {
    let marker_start = content.rfind(ID_MARKER_PREFIX)?;
    let marker = content[marker_start..].to_owned();
    let message_id = id_from_content(&marker)?.to_owned();
    let visible_content = without_marker_separator(&content[..marker_start]).to_owned();
    *content = visible_content;
    Some(message_id)
}

pub(super) fn strip_id_marker(content: &str) -> String {
    let Some(marker_start) = content.rfind(ID_MARKER_PREFIX) else {
        return content.to_owned();
    };
    let marker = &content[marker_start..];
    if id_from_content(marker).is_none() {
        return content.to_owned();
    }
    without_marker_separator(&content[..marker_start]).to_owned()
}

fn without_marker_separator(content: &str) -> &str {
    content.strip_suffix('\n').unwrap_or(content)
}

pub(super) fn user_content(prompt: &WatchWebQueuedPrompt) -> Vec<UserContentPart> {
    let mut content = Vec::with_capacity(prompt.attachments.len() + 1);
    if !prompt.content.is_empty() {
        content.push(UserContentPart::Text {
            text: prompt.content.clone(),
        });
    }
    content.extend(
        prompt
            .attachments
            .iter()
            .map(|attachment| match attachment {
                WatchWebQueuedAttachment::Image { source, .. } => UserContentPart::Image {
                    source: source.clone(),
                    available: false,
                },
                WatchWebQueuedAttachment::File { name, .. } => {
                    UserContentPart::File { name: name.clone() }
                }
            }),
    );
    content
}

pub(super) fn chat_item(prompt: &WatchWebQueuedPrompt) -> ChatItem {
    if prompt.action_event_kind.is_some() {
        return action_event_item(prompt, Some(prompt.sent_at.to_rfc3339()));
    }

    ChatItem::QueuedUser {
        content: user_content(prompt),
        queued_prompt_id: prompt.message_id.clone(),
        undelivered: false,
        when_idle: prompt.hold.is_some_and(WatchWebPromptHold::is_held),
        turn_failed: prompt.hold == Some(WatchWebPromptHold::HeldAfterFailedTurn),
        from: None,
        timestamp: Some(prompt.sent_at.to_rfc3339()),
    }
}

fn action_event_item(prompt: &WatchWebQueuedPrompt, timestamp: Option<String>) -> ChatItem {
    match &prompt.action_event_data {
        Some(WatchWebPromptEventData::LaterUntilDone(event_data)) => {
            ChatItem::LaterUntilDoneEvent {
                kind: EventKind::Armyknife,
                text: super::action_event::later_until_done_event_text(event_data),
                failed: false,
                timestamp,
                targets: event_data.targets.clone(),
                set_at: event_data.set_at.to_rfc3339(),
            }
        }
        Some(WatchWebPromptEventData::Todo(todo)) => ChatItem::TodoResolutionEvent {
            kind: EventKind::Armyknife,
            text: prompt.content.clone(),
            failed: false,
            timestamp,
            todo: todo.clone(),
            files: prompt
                .attachments
                .iter()
                .filter_map(|attachment| match attachment {
                    WatchWebQueuedAttachment::File { name, .. } => Some(name.clone()),
                    WatchWebQueuedAttachment::Image { .. } => None,
                })
                .collect(),
        },
        None => ChatItem::Event {
            kind: EventKind::Armyknife,
            text: prompt.content.clone(),
            failed: false,
            timestamp,
        },
    }
}

pub(super) fn resolve_transcript_messages(
    messages: &mut [ChatItem],
    queued_prompts: &[WatchWebQueuedPrompt],
) -> Vec<i64> {
    let prompts_by_message_id = queued_prompts
        .iter()
        .filter_map(|prompt| {
            prompt
                .message_id
                .as_deref()
                .map(|message_id| (message_id, prompt))
        })
        .collect::<HashMap<_, _>>();
    let mut resolved = Vec::new();
    for message in messages {
        let message_id = match message {
            ChatItem::User { text, .. } => remove_id_marker(text),
            ChatItem::UserWithContent { content, .. } => {
                content.iter_mut().find_map(|part| match part {
                    UserContentPart::Text { text } => remove_id_marker(text),
                    UserContentPart::Image { .. } | UserContentPart::File { .. } => None,
                })
            }
            ChatItem::Event { text, .. } | ChatItem::LaterUntilDoneEvent { text, .. } => {
                remove_id_marker(text)
            }
            _ => None,
        };
        let Some(message_id) = message_id else {
            continue;
        };
        let prompt = prompts_by_message_id.get(message_id.as_str()).copied();
        if let Some(prompt) = prompt
            && prompt.action_event_kind.is_some()
        {
            let timestamp = match message {
                ChatItem::User { timestamp, .. }
                | ChatItem::UserWithContent { timestamp, .. }
                | ChatItem::Event { timestamp, .. }
                | ChatItem::LaterUntilDoneEvent { timestamp, .. } => timestamp.clone(),
                _ => None,
            };
            *message = action_event_item(prompt, timestamp);
            if !prompt.resolved {
                resolved.push(prompt.id);
            }
            continue;
        }
        let Some(prompt) = prompt else {
            continue;
        };
        if matches!(
            message,
            ChatItem::Event { .. } | ChatItem::LaterUntilDoneEvent { .. }
        ) {
            if !prompt.resolved {
                resolved.push(prompt.id);
            }
            continue;
        }
        let (id, timestamp, from, rewind_id) = match message {
            ChatItem::User {
                id,
                timestamp,
                from,
                rewind_id,
                ..
            }
            | ChatItem::UserWithContent {
                id,
                timestamp,
                from,
                rewind_id,
                ..
            } => (
                id.clone(),
                timestamp.clone(),
                from.clone(),
                rewind_id.clone(),
            ),
            _ => continue,
        };
        let content = user_content(prompt);
        *message = if prompt.attachments.is_empty() {
            ChatItem::User {
                id,
                text: prompt.content.clone(),
                from,
                timestamp,
                rewind_id,
                queued_prompt_id: prompt.message_id.clone(),
            }
        } else {
            ChatItem::UserWithContent {
                id,
                content,
                from,
                timestamp,
                rewind_id,
                queued_prompt_id: prompt.message_id.clone(),
            }
        };
        if !prompt.resolved {
            resolved.push(prompt.id);
        }
    }
    resolved
}

pub(super) fn append_unresolved_prompts(
    messages: &mut Vec<ChatItem>,
    queued_prompts: &[WatchWebQueuedPrompt],
    resolved_prompt_ids: &[i64],
    transcript_timestamps: &HashMap<String, DateTime<Utc>>,
) {
    append_recorded_later_events(
        messages,
        queued_prompts,
        resolved_prompt_ids,
        transcript_timestamps,
    );
    let resolved_prompt_ids = resolved_prompt_ids.iter().copied().collect::<HashSet<_>>();
    for prompt in queued_prompts {
        if !prompt.resolved && !resolved_prompt_ids.contains(&prompt.id) {
            messages.push(chat_item(prompt));
        }
    }
}

pub(super) fn append_recorded_later_events(
    messages: &mut Vec<ChatItem>,
    queued_prompts: &[WatchWebQueuedPrompt],
    resolved_prompt_ids: &[i64],
    transcript_timestamps: &HashMap<String, DateTime<Utc>>,
) {
    let resolved_prompt_ids = resolved_prompt_ids.iter().copied().collect::<HashSet<_>>();
    let mut events = Vec::new();
    for prompt in queued_prompts {
        if !prompt.resolved || resolved_prompt_ids.contains(&prompt.id) {
            continue;
        }
        let Some(WatchWebPromptEventData::LaterUntilDone(event_data)) = &prompt.action_event_data
        else {
            continue;
        };
        if !event_data.recorded_without_delivery {
            continue;
        }
        events.push((event_data.set_at, chat_item(prompt)));
    }
    if events.is_empty() {
        return;
    }
    events.sort_by_key(|(timestamp, _)| *timestamp);

    let timestamps = messages
        .iter()
        .map(|message| parsed_message_timestamp(message, transcript_timestamps))
        .collect::<Vec<_>>();
    let ordered_timestamps = timestamps.iter().flatten().copied().collect::<Vec<_>>();
    if ordered_timestamps.windows(2).all(|pair| pair[0] <= pair[1]) {
        let mut merged = Vec::with_capacity(messages.len() + events.len());
        let mut events = events.into_iter().peekable();
        for (message, timestamp) in messages.drain(..).zip(timestamps) {
            if let Some(timestamp) = timestamp {
                while events
                    .peek()
                    .is_some_and(|(event_timestamp, _)| *event_timestamp < timestamp)
                {
                    if let Some((_, event)) = events.next() {
                        merged.push(event);
                    }
                }
            }
            merged.push(message);
        }
        merged.extend(events.map(|(_, event)| event));
        *messages = merged;
        return;
    }

    let mut timestamps = timestamps;
    for (event_timestamp, event) in events {
        let index = timestamps
            .iter()
            .position(|timestamp| timestamp.is_some_and(|timestamp| timestamp > event_timestamp))
            .unwrap_or(messages.len());
        messages.insert(index, event);
        timestamps.insert(index, Some(event_timestamp));
    }
}

fn parsed_message_timestamp(
    message: &ChatItem,
    transcript_timestamps: &HashMap<String, DateTime<Utc>>,
) -> Option<DateTime<Utc>> {
    if let ChatItem::Assistant { id: Some(id), .. } = message {
        return transcript_timestamps.get(id).copied();
    }
    message_timestamp(message)
        .and_then(|timestamp| DateTime::parse_from_rfc3339(timestamp).ok())
        .map(|timestamp| timestamp.with_timezone(&Utc))
}

fn message_timestamp(message: &ChatItem) -> Option<&str> {
    match message {
        ChatItem::User { timestamp, .. }
        | ChatItem::QueuedUser { timestamp, .. }
        | ChatItem::UserWithContent { timestamp, .. }
        | ChatItem::Peer { timestamp, .. }
        | ChatItem::Event { timestamp, .. }
        | ChatItem::LaterUntilDoneEvent { timestamp, .. }
        | ChatItem::TodoResolutionEvent { timestamp, .. }
        | ChatItem::FileAttachment { timestamp, .. } => timestamp.as_deref(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use chrono::{TimeZone, Utc};
    use rstest::rstest;

    use super::{
        add_id_marker, append_unresolved_prompts, chat_item, id_from_content,
        resolve_transcript_messages, strip_id_marker,
    };
    use crate::commands::agent::store::{
        TodoResolution, WatchWebActionEventData, WatchWebActionEventKind, WatchWebPromptEventData,
        WatchWebQueuedAttachment, WatchWebQueuedPrompt, WatchWebTodoEventData, WatchWebWaitTarget,
        WatchWebWaitTargetKind,
    };
    use crate::commands::agent::watch_web::messages::{ChatItem, EventKind, UserContentPart};

    #[rstest]
    #[case::empty("")]
    #[case::without_trailing_newline("A fixture request.")]
    #[case::with_trailing_newline("A fixture request.\n")]
    fn marker_round_trip_preserves_visible_content(#[case] content: &str) {
        let marked = add_id_marker(content, "fixture-message-cyan");

        assert_eq!(
            (id_from_content(&marked), strip_id_marker(&marked)),
            (Some("fixture-message-cyan"), content.to_owned()),
        );
    }

    #[rstest]
    #[case::todo_completed("armyknife-todo-completed", "The user marked a task complete.")]
    #[case::todo_rejected("armyknife-todo-rejected", "The user rejected a task.")]
    #[case::decision_change("armyknife-decision-change", "Requested a decision change.")]
    #[case::vibe_on("armyknife-vibe-mode-on", "Vibe mode turned on.")]
    #[case::vibe_off("armyknife-vibe-mode-off", "Vibe mode turned off.")]
    fn tagged_action_prompts_stay_user_content_without_recorded_kind(
        #[case] tag: &str,
        #[case] body: &str,
    ) {
        let prompt = WatchWebQueuedPrompt {
            id: 7,
            message_id: Some("armyknife-action:fixture-message-cyan".to_owned()),
            content: format!("<{tag}>{body}</{tag}>"),
            action_event_kind: None,
            action_event_data: None,
            attachments: Vec::<WatchWebQueuedAttachment>::new(),
            resolved: false,
            receiver_pid: None,
            sent_at: Utc::now(),
            hold: None,
        };

        assert_eq!(
            {
                let mut messages = Vec::new();
                append_unresolved_prompts(
                    &mut messages,
                    std::slice::from_ref(&prompt),
                    &[],
                    &HashMap::new(),
                );
                messages
            },
            vec![ChatItem::QueuedUser {
                content: vec![UserContentPart::Text {
                    text: format!("<{tag}>{body}</{tag}>"),
                }],
                queued_prompt_id: prompt.message_id.clone(),
                undelivered: false,
                when_idle: false,
                turn_failed: false,
                from: None,
                timestamp: Some(prompt.sent_at.to_rfc3339()),
            }],
        );
    }

    #[test]
    fn recorded_action_kind_renders_an_event_without_reading_prompt_tags() {
        let prompt = WatchWebQueuedPrompt {
            id: 8,
            message_id: Some("armyknife-action:fixture-message-violet".to_owned()),
            content: "Vibe mode turned on".to_owned(),
            action_event_kind: Some(WatchWebActionEventKind::VibeModeOn),
            action_event_data: None,
            attachments: Vec::<WatchWebQueuedAttachment>::new(),
            resolved: false,
            receiver_pid: None,
            sent_at: Utc::now(),
            hold: None,
        };

        assert_eq!(
            chat_item(&prompt),
            ChatItem::Event {
                kind: EventKind::Armyknife,
                text: "Vibe mode turned on".to_owned(),
                failed: false,
                timestamp: Some(prompt.sent_at.to_rfc3339()),
            },
        );
    }

    #[rstest]
    #[case::without_attachments(Vec::new(), &[])]
    #[case::with_files_and_an_image(
        vec![
            WatchWebQueuedAttachment::File {
                name: "sample.csv".to_owned(),
                path: Some("/fixture/sample.csv".to_owned()),
            },
            WatchWebQueuedAttachment::Image {
                source: "/fixture/image.png".to_owned(),
                path: None,
            },
            WatchWebQueuedAttachment::File {
                name: "notes.txt".to_owned(),
                path: None,
            },
        ],
        &["sample.csv", "notes.txt"],
    )]
    fn resolved_todo_event_keeps_its_todo_while_queued_and_after_delivery(
        #[case] attachments: Vec<WatchWebQueuedAttachment>,
        #[case] expected_files: &[&str],
    ) {
        let sent_at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
        let message_id = "armyknife-action:fixture-message-teal";
        let prompt = WatchWebQueuedPrompt {
            id: 9,
            message_id: Some(message_id.to_owned()),
            content:
                "The user rejected the to-do: Check the page。 Then the footer. No longer needed."
                    .to_owned(),
            action_event_kind: Some(WatchWebActionEventKind::TodoRejected),
            action_event_data: Some(WatchWebPromptEventData::Todo(WatchWebTodoEventData {
                seq: 2,
                title: "Check the page。\nThen the footer".to_owned(),
                resolution: TodoResolution::Rejected,
                comment: Some("No longer\nneeded.".to_owned()),
            })),
            attachments,
            resolved: false,
            receiver_pid: None,
            sent_at,
            hold: None,
        };
        let mut delivered = [ChatItem::Event {
            kind: EventKind::Armyknife,
            text: add_id_marker("Delivered text", message_id),
            failed: false,
            timestamp: Some(sent_at.to_rfc3339()),
        }];
        let resolved = resolve_transcript_messages(&mut delivered, std::slice::from_ref(&prompt));
        let mut expected = serde_json::json!({
            "type": "event",
            "kind": "armyknife",
            "text": "The user rejected the to-do: Check the page。 Then the footer. No longer needed.",
            "failed": false,
            "timestamp": sent_at.to_rfc3339(),
            "todo": {
                "seq": 2,
                "title": "Check the page。\nThen the footer",
                "resolution": "rejected",
                "comment": "No longer\nneeded.",
            },
        });
        if !expected_files.is_empty() {
            expected["files"] = serde_json::json!(expected_files);
        }

        assert_eq!(
            (
                serde_json::to_value(chat_item(&prompt)).unwrap(),
                serde_json::to_value(&delivered).unwrap(),
                resolved,
            ),
            (expected.clone(), serde_json::json!([expected]), vec![9]),
        );
    }

    #[test]
    fn later_until_done_event_exposes_target_metadata_and_uses_titles_for_display() {
        let set_at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
        let event_data = WatchWebActionEventData {
            targets: vec![
                WatchWebWaitTarget {
                    id: "https://github.com/example-team/sample-repo/pull/23".to_owned(),
                    kind: WatchWebWaitTargetKind::GithubPullRequest,
                    reference: "https://github.com/example-team/sample-repo/pull/23".to_owned(),
                    title: "Fixture pull request".to_owned(),
                    url: Some("https://github.com/example-team/sample-repo/pull/23".to_owned()),
                    state: "waiting".to_owned(),
                    condition: None,
                },
                WatchWebWaitTarget {
                    id: "fixture-task-id".to_owned(),
                    kind: WatchWebWaitTargetKind::TqTask,
                    reference: "fixture-task-id".to_owned(),
                    title: String::new(),
                    url: None,
                    state: "waiting".to_owned(),
                    condition: None,
                },
            ],
            set_at,
            attempted_question_request_ids: Vec::new(),
            sent_question_request_ids: Vec::new(),
            recorded_without_delivery: false,
        };
        let prompt = WatchWebQueuedPrompt {
            id: 12,
            message_id: Some("armyknife-action:fixture-message-amber".to_owned()),
            content: "Later until Fixture pull request, fixture-task-id".to_owned(),
            action_event_kind: Some(WatchWebActionEventKind::LaterUntilDone),
            action_event_data: Some(WatchWebPromptEventData::LaterUntilDone(event_data)),
            attachments: Vec::new(),
            resolved: false,
            receiver_pid: None,
            sent_at: set_at,
            hold: None,
        };

        assert_eq!(
            serde_json::to_value(chat_item(&prompt)).unwrap(),
            serde_json::json!({
                "type": "event",
                "kind": "armyknife",
                "text": "Later until Fixture pull request, fixture-task-id",
                "failed": false,
                "timestamp": set_at.to_rfc3339(),
                "targets": [
                    {
                        "id": "https://github.com/example-team/sample-repo/pull/23",
                        "kind": "github_pull_request",
                        "reference": "https://github.com/example-team/sample-repo/pull/23",
                        "title": "Fixture pull request",
                        "url": "https://github.com/example-team/sample-repo/pull/23",
                        "state": "waiting",
                    },
                    {
                        "id": "fixture-task-id",
                        "kind": "tq_task",
                        "reference": "fixture-task-id",
                        "title": "",
                        "url": null,
                        "state": "waiting",
                    },
                ],
                "setAt": set_at.to_rfc3339(),
            }),
        );
    }

    #[test]
    fn undelivered_later_event_is_inserted_at_its_recorded_time() {
        let earlier = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 4).unwrap();
        let recorded_at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
        let later = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 6).unwrap();
        let event_data = WatchWebActionEventData {
            targets: vec![WatchWebWaitTarget {
                id: "fixture-task-id".to_owned(),
                kind: WatchWebWaitTargetKind::TqTask,
                reference: "fixture-task-id".to_owned(),
                title: "Fixture task".to_owned(),
                url: None,
                state: "waiting".to_owned(),
                condition: None,
            }],
            set_at: recorded_at,
            attempted_question_request_ids: Vec::new(),
            sent_question_request_ids: Vec::new(),
            recorded_without_delivery: true,
        };
        let prompt = WatchWebQueuedPrompt {
            id: 15,
            message_id: Some("armyknife-action:fixture-message-olive".to_owned()),
            content: "Later until Fixture task".to_owned(),
            action_event_kind: Some(WatchWebActionEventKind::LaterUntilDone),
            action_event_data: Some(WatchWebPromptEventData::LaterUntilDone(event_data)),
            attachments: Vec::new(),
            resolved: true,
            receiver_pid: None,
            sent_at: recorded_at,
            hold: None,
        };
        let mut messages = vec![
            ChatItem::User {
                id: Some("fixture-user-earlier".to_owned()),
                text: "Earlier message".to_owned(),
                rewind_id: None,
                queued_prompt_id: None,
                timestamp: Some(earlier.to_rfc3339()),
                from: None,
            },
            ChatItem::User {
                id: Some("fixture-user-later".to_owned()),
                text: "Later message".to_owned(),
                rewind_id: None,
                queued_prompt_id: None,
                timestamp: Some(later.to_rfc3339()),
                from: None,
            },
        ];

        append_unresolved_prompts(&mut messages, &[prompt], &[], &HashMap::new());

        assert_eq!(
            messages,
            vec![
                ChatItem::User {
                    id: Some("fixture-user-earlier".to_owned()),
                    text: "Earlier message".to_owned(),
                    rewind_id: None,
                    queued_prompt_id: None,
                    timestamp: Some(earlier.to_rfc3339()),
                    from: None,
                },
                ChatItem::LaterUntilDoneEvent {
                    kind: EventKind::Armyknife,
                    text: "Later until Fixture task".to_owned(),
                    failed: false,
                    timestamp: Some(recorded_at.to_rfc3339()),
                    targets: vec![WatchWebWaitTarget {
                        id: "fixture-task-id".to_owned(),
                        kind: WatchWebWaitTargetKind::TqTask,
                        reference: "fixture-task-id".to_owned(),
                        title: "Fixture task".to_owned(),
                        url: None,
                        state: "waiting".to_owned(),
                        condition: None,
                    }],
                    set_at: recorded_at.to_rfc3339(),
                },
                ChatItem::User {
                    id: Some("fixture-user-later".to_owned()),
                    text: "Later message".to_owned(),
                    rewind_id: None,
                    queued_prompt_id: None,
                    timestamp: Some(later.to_rfc3339()),
                    from: None,
                },
            ],
        );
    }

    #[test]
    fn recorded_action_kind_matches_an_id_bearing_user_message() {
        let message_id = "armyknife-action:fixture-message-teal";
        let timestamp = Some("2026-06-01T12:05:00+00:00".to_owned());
        let mut messages = [ChatItem::User {
            id: Some("fixture-user-record".to_owned()),
            text: add_id_marker("Vibe mode turned on", message_id),
            from: None,
            timestamp: timestamp.clone(),
            rewind_id: Some("fixture-turn".to_owned()),
            queued_prompt_id: None,
        }];
        let prompt = WatchWebQueuedPrompt {
            id: 9,
            message_id: Some(message_id.to_owned()),
            content: "Vibe mode turned on".to_owned(),
            action_event_kind: Some(WatchWebActionEventKind::VibeModeOn),
            action_event_data: None,
            attachments: Vec::new(),
            resolved: false,
            receiver_pid: None,
            sent_at: Utc::now(),
            hold: None,
        };

        let resolved = resolve_transcript_messages(&mut messages, &[prompt]);

        assert_eq!(
            (messages, resolved),
            (
                [ChatItem::Event {
                    kind: EventKind::Armyknife,
                    text: "Vibe mode turned on".to_owned(),
                    failed: false,
                    timestamp,
                }],
                vec![9],
            ),
        );
    }

    #[rstest]
    #[case::vibe(
        "<armyknife-vibe-mode-on>watch-web からユーザーが vibe mode を on にしました。</armyknife-vibe-mode-on>"
    )]
    #[case::todo("<armyknife-todo-completed>A user-authored fixture.</armyknife-todo-completed>")]
    #[case::decision(
        "<armyknife-decision-change>A user-authored fixture.</armyknife-decision-change>"
    )]
    fn user_text_with_an_action_tag_stays_queued_user_content(#[case] content: &str) {
        let prompt = WatchWebQueuedPrompt {
            id: 7,
            message_id: Some("fixture-message-cyan".to_owned()),
            content: content.to_owned(),
            action_event_kind: None,
            action_event_data: None,
            attachments: Vec::<WatchWebQueuedAttachment>::new(),
            resolved: false,
            receiver_pid: None,
            sent_at: Utc::now(),
            hold: None,
        };

        assert_eq!(
            chat_item(&prompt),
            ChatItem::QueuedUser {
                content: vec![UserContentPart::Text {
                    text: prompt.content.clone(),
                }],
                queued_prompt_id: Some("fixture-message-cyan".to_owned()),
                undelivered: false,
                when_idle: false,
                turn_failed: false,
                from: None,
                timestamp: Some(prompt.sent_at.to_rfc3339()),
            },
        );
    }

    #[test]
    fn action_tag_without_a_queue_row_stays_a_user_message() {
        let timestamp = Some("2026-06-01T12:05:00+00:00".to_owned());
        let mut messages = [ChatItem::User {
            id: None,
            text: add_id_marker(
                "<armyknife-vibe-mode-on>watch-web からユーザーが vibe mode を on にしました。</armyknife-vibe-mode-on>",
                "armyknife-action:fixture-message-lilac",
            ),
            from: None,
            timestamp: timestamp.clone(),
            rewind_id: Some("fixture-turn-id".to_owned()),
            queued_prompt_id: None,
        }];

        let resolved = resolve_transcript_messages(&mut messages, &[]);

        assert_eq!(
            (messages, resolved),
            (
                [ChatItem::User {
                    id: None,
                    text: "<armyknife-vibe-mode-on>watch-web からユーザーが vibe mode を on にしました。</armyknife-vibe-mode-on>".to_owned(),
                    from: None,
                    timestamp,
                    rewind_id: Some("fixture-turn-id".to_owned()),
                    queued_prompt_id: None,
                }],
                Vec::<i64>::new(),
            ),
        );
    }

    #[test]
    fn matched_action_id_without_recorded_kind_stays_user_content() {
        let message_id = "armyknife-action:fixture-message-violet";
        let content = "<armyknife-todo-completed>A recorded request.</armyknife-todo-completed>";
        let mut messages = [ChatItem::User {
            id: Some("fixture-turn:0".to_owned()),
            text: add_id_marker(content, message_id),
            from: None,
            timestamp: Some("2026-06-01T12:05:00+00:00".to_owned()),
            rewind_id: Some("fixture-turn".to_owned()),
            queued_prompt_id: None,
        }];
        let prompts = [WatchWebQueuedPrompt {
            id: 13,
            message_id: Some(message_id.to_owned()),
            content: content.to_owned(),
            action_event_kind: None,
            action_event_data: None,
            attachments: Vec::new(),
            resolved: false,
            receiver_pid: None,
            sent_at: Utc::now(),
            hold: None,
        }];

        assert_eq!(
            (
                resolve_transcript_messages(&mut messages, &prompts),
                messages,
            ),
            (
                vec![13],
                [ChatItem::User {
                    id: Some("fixture-turn:0".to_owned()),
                    text: content.to_owned(),
                    from: None,
                    timestamp: Some("2026-06-01T12:05:00+00:00".to_owned()),
                    rewind_id: Some("fixture-turn".to_owned()),
                    queued_prompt_id: Some(message_id.to_owned()),
                }],
            ),
        );
    }

    #[test]
    fn transcript_attachments_are_replaced_with_the_saved_attachment_list() {
        let message_id = "fixture-message-lilac";
        let mut messages = [ChatItem::User {
            id: Some("fixture-user-message".to_owned()),
            text: add_id_marker(
                indoc::indoc! {"
                    User request.

                    Attached file(s):
                    - attachment-store/fixture.txt
                "},
                message_id,
            ),
            from: None,
            timestamp: Some("2026-06-01T12:05:00+00:00".to_owned()),
            rewind_id: Some("fixture-user-message".to_owned()),
            queued_prompt_id: None,
        }];
        let prompts = [WatchWebQueuedPrompt {
            id: 12,
            message_id: Some(message_id.to_owned()),
            content: "User request.".to_owned(),
            action_event_kind: None,
            action_event_data: None,
            attachments: vec![
                WatchWebQueuedAttachment::File {
                    name: "fixture.txt".to_owned(),
                    path: None,
                },
                WatchWebQueuedAttachment::Image {
                    source: "/fixture/image.png".to_owned(),
                    path: None,
                },
            ],
            resolved: false,
            receiver_pid: None,
            sent_at: Utc::now(),
            hold: None,
        }];

        assert_eq!(
            (
                resolve_transcript_messages(&mut messages, &prompts),
                messages,
            ),
            (
                vec![12],
                [ChatItem::UserWithContent {
                    id: Some("fixture-user-message".to_owned()),
                    content: vec![
                        UserContentPart::Text {
                            text: "User request.".to_owned(),
                        },
                        UserContentPart::File {
                            name: "fixture.txt".to_owned(),
                        },
                        UserContentPart::Image {
                            source: "/fixture/image.png".to_owned(),
                            available: false,
                        },
                    ],
                    from: None,
                    timestamp: Some("2026-06-01T12:05:00+00:00".to_owned()),
                    rewind_id: Some("fixture-user-message".to_owned()),
                    queued_prompt_id: Some(message_id.to_owned()),
                }],
            ),
        );
    }

    #[test]
    fn resolved_event_prompt_is_not_marked_resolved_again() {
        let prompt = WatchWebQueuedPrompt {
            id: 7,
            message_id: Some("armyknife-action:fixture-message-cyan".to_owned()),
            content: "<armyknife-vibe-mode-on>watch-web からユーザーが vibe mode を on にしました。</armyknife-vibe-mode-on>"
                .to_owned(),
            action_event_kind: None,
            action_event_data: None,
            attachments: Vec::<WatchWebQueuedAttachment>::new(),
            resolved: true,
            receiver_pid: None,
            sent_at: Utc::now(),
            hold: None,
        };
        let mut messages = [ChatItem::Event {
            kind: EventKind::Armyknife,
            text: add_id_marker(
                "Vibe mode turned on",
                "armyknife-action:fixture-message-cyan",
            ),
            failed: false,
            timestamp: Some(prompt.sent_at.to_rfc3339()),
        }];

        assert_eq!(
            resolve_transcript_messages(&mut messages, &[prompt]),
            Vec::<i64>::new(),
        );
    }
}
