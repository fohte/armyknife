use std::{collections::HashSet, path::Path};

use anyhow::Result;

use crate::commands::agent::store::{WatchWebPromptHold, WatchWebQueuedPrompt};
use crate::commands::agent::types::{Engine, MAIN_THREAD_AGENT_KEY, Session};
use crate::commands::agent::user_turn::is_ask_user_question;

use super::cache::{MessageCacheKey, MessageCacheRecords};
use super::file_attachments::merge_stored_files;
use super::incremental::{
    TranscriptRangeContext, cached_parser_covers_epoch, filter_after_tail_window,
    parse_initial_or_full, parse_initial_or_full_for_range,
};
use super::pending_permissions::{collect_pending_permission_cards, permission_denied_cards};
use super::proposals::proposal_chat_item;
use super::questions::attach_question_request_if_present;
use super::routes::RouteLoaders;
use super::session_titles::{parent_session, resolve_peer_session_titles};
use super::transcript_path::archived_codex_transcript_path;
use super::{ChatItem, ConversationResponse, TranscriptInput, cache, command_source, parser};

mod cached;

use cached::CachedRefresh;

struct ConversationLoadOptions<'a> {
    tail_window_limit: Option<usize>,
    mark_resolved_queued_prompts: bool,
    range: TranscriptRangeContext<'a>,
}

pub(super) fn load_conversation_with_queued_prompts(
    session_id: &str,
    load_session: impl FnMut(&str) -> Result<Option<Session>>,
    load_user_marker: impl FnOnce(&str) -> Result<Option<String>>,
    loaders: &RouteLoaders,
) -> Result<Option<ConversationResponse>> {
    load_conversation_with_queued_prompts_for_range(
        session_id,
        load_session,
        load_user_marker,
        loaders,
        None,
        None,
        false,
    )
}

pub(super) fn load_conversation_with_queued_prompts_for_range(
    session_id: &str,
    load_session: impl FnMut(&str) -> Result<Option<Session>>,
    load_user_marker: impl FnOnce(&str) -> Result<Option<String>>,
    loaders: &RouteLoaders,
    requested_epoch: Option<&str>,
    older_page_limit: Option<usize>,
    require_full_history: bool,
) -> Result<Option<ConversationResponse>> {
    load_conversation_with_tail_window_and_marker_updates(
        session_id,
        load_session,
        load_user_marker,
        loaders,
        ConversationLoadOptions {
            tail_window_limit: None,
            mark_resolved_queued_prompts: true,
            range: TranscriptRangeContext {
                requested_epoch,
                older_page_limit,
                require_full_history,
            },
        },
    )
}

pub(in crate::commands::agent::watch_web) fn conversation_contains_markdown_source(
    session_id: &str,
    load_session: impl FnMut(&str) -> Result<Option<Session>>,
    load_user_marker: impl FnOnce(&str) -> Result<Option<String>>,
    loaders: &RouteLoaders,
    expected_message: &str,
) -> Result<bool> {
    let conversation =
        load_conversation_without_marking(session_id, load_session, load_user_marker, loaders)?;
    Ok(conversation.is_some_and(|conversation| {
        command_source::contains_markdown_source(&conversation.messages, expected_message)
    }))
}

/// Whether the conversation still lists the message as waiting to be read: `Some(undelivered)`,
/// or `None` when it does not.
pub(in crate::commands::agent::watch_web) fn queued_message_undelivered(
    session_id: &str,
    load_session: impl FnMut(&str) -> Result<Option<Session>>,
    load_user_marker: impl FnOnce(&str) -> Result<Option<String>>,
    loaders: &RouteLoaders,
    message_id: &str,
) -> Result<Option<bool>> {
    let conversation =
        load_conversation_without_marking(session_id, load_session, load_user_marker, loaders)?;
    Ok(conversation.and_then(|conversation| {
        conversation
            .messages
            .iter()
            .find_map(|message| match message {
                ChatItem::QueuedUser {
                    queued_prompt_id: Some(id),
                    undelivered,
                    ..
                } if id == message_id => Some(*undelivered),
                _ => None,
            })
    }))
}

/// The conversation as the screen shows it, read without recording what it resolves.
fn load_conversation_without_marking(
    session_id: &str,
    load_session: impl FnMut(&str) -> Result<Option<Session>>,
    load_user_marker: impl FnOnce(&str) -> Result<Option<String>>,
    loaders: &RouteLoaders,
) -> Result<Option<ConversationResponse>> {
    load_conversation_with_tail_window_and_marker_updates(
        session_id,
        load_session,
        load_user_marker,
        loaders,
        ConversationLoadOptions {
            tail_window_limit: None,
            mark_resolved_queued_prompts: false,
            range: TranscriptRangeContext::default(),
        },
    )
}

pub(super) fn load_conversation_with_initial_tail_window(
    session_id: &str,
    load_session: impl FnMut(&str) -> Result<Option<Session>>,
    load_user_marker: impl FnOnce(&str) -> Result<Option<String>>,
    loaders: &RouteLoaders,
    message_limit: usize,
) -> Result<Option<ConversationResponse>> {
    load_conversation_with_tail_window_and_marker_updates(
        session_id,
        load_session,
        load_user_marker,
        loaders,
        ConversationLoadOptions {
            tail_window_limit: Some(message_limit),
            mark_resolved_queued_prompts: true,
            range: TranscriptRangeContext::default(),
        },
    )
}

fn load_conversation_with_tail_window_and_marker_updates(
    session_id: &str,
    load_session: impl FnMut(&str) -> Result<Option<Session>>,
    load_user_marker: impl FnOnce(&str) -> Result<Option<String>>,
    loaders: &RouteLoaders,
    options: ConversationLoadOptions<'_>,
) -> Result<Option<ConversationResponse>> {
    let codex_home = crate::shared::dirs::codex_home_dir();
    load_conversation_with_tail_window_from(
        session_id,
        load_session,
        load_user_marker,
        loaders,
        codex_home.as_deref(),
        options,
    )
}

fn load_conversation_with_tail_window_from(
    session_id: &str,
    mut load_session: impl FnMut(&str) -> Result<Option<Session>>,
    load_user_marker: impl FnOnce(&str) -> Result<Option<String>>,
    loaders: &RouteLoaders,
    codex_home: Option<&Path>,
    options: ConversationLoadOptions<'_>,
) -> Result<Option<ConversationResponse>> {
    let Some(mut session) = load_session(session_id)? else {
        return Ok(None);
    };
    if let Some(path) = archived_codex_transcript_path(
        session.engine,
        session.transcript_path.as_deref(),
        codex_home,
    )? {
        session.transcript_path = Some(path);
    }
    let user_marker = if session.engine == Engine::Claude {
        load_user_marker(session_id)?
    } else {
        None
    };
    let queued_prompts = (loaders.queued_prompts)(session_id)?;
    let peer_out_messages = (loaders.peer_out_messages)(session_id)?;
    let proposals = (loaders.proposals)(session_id)?;
    let proposal_items = proposals
        .iter()
        .map(proposal_chat_item)
        .collect::<Result<Vec<_>>>()?;
    let todos = (loaders.todos)(session_id)?;
    let agent_files = (loaders.agent_files)(session_id)?;
    let permission_denials = (loaders.permission_denials)(session_id)?;
    let mut additional_cards = permission_denied_cards(&permission_denials);
    let parent = parent_session(&session, &mut load_session)?;
    let main_permission_pending = session
        .pending_permission_agent_ids
        .contains(MAIN_THREAD_AGENT_KEY);
    let main_permission_request_id = session
        .pending_permission_request_ids
        .get(MAIN_THREAD_AGENT_KEY)
        .cloned();
    let main_permission_data = main_permission_request_id
        .as_deref()
        .map(|request_id| (loaders.permission_request_data)(session_id, request_id))
        .transpose()?
        .flatten();
    let main_permission_is_question = main_permission_data
        .as_ref()
        .and_then(|data| data.tool_name.as_deref())
        == Some("AskUserQuestion")
        || (main_permission_data.is_none() && is_ask_user_question(&session));
    let pending_tool = if main_permission_pending && !main_permission_is_question {
        main_permission_data.as_ref()
    } else {
        None
    };
    let has_unresolved_prompts_with_pid = queued_prompts
        .iter()
        .any(|prompt| !prompt.resolved && prompt.receiver_pid.is_some());
    let undelivered_prompt_ids = if session.engine == Engine::Claude
        && has_unresolved_prompts_with_pid
    {
        let current_pid = (loaders.current_peer_pid)(&session.session_id);
        super::queued_prompt_delivery::undelivered_prompt_ids(&queued_prompts, current_pid, |pid| {
            (loaders.process_is_alive)(pid)
        })
    } else {
        // Held messages given up on are undelivered whatever the engine.
        queued_prompts
            .iter()
            .filter(|prompt| {
                !prompt.resolved && prompt.hold == Some(WatchWebPromptHold::Undelivered)
            })
            .map(|prompt| prompt.id)
            .collect()
    };
    let cache_key = MessageCacheKey::new(
        &session,
        parent.clone(),
        user_marker.clone(),
        queued_prompts.clone(),
        undelivered_prompt_ids.clone(),
        peer_out_messages.clone(),
        MessageCacheRecords {
            proposals: proposals.clone(),
            todos: todos.clone(),
            agent_files: agent_files.clone(),
            permission_denials: permission_denials.clone(),
        },
    )?;
    let mut range = options.range;
    // Codex always reads the whole transcript, so a second cache would only hold a copy.
    let mut message_cache = if range.require_full_history && session.engine == Engine::Claude {
        &loaders.full_history_message_cache
    } else {
        &loaders.message_cache
    };
    let initial_epoch = options.tail_window_limit.is_some() && session.engine == Engine::Claude;
    let cached_refresh = CachedRefresh {
        session_id,
        session: &session,
        loaders,
        initial_epoch,
        mark_resolved_queued_prompts: options.mark_resolved_queued_prompts,
        permission_request_id: main_permission_request_id.as_deref(),
        permission_data: main_permission_data.as_ref(),
        queued_prompts: &queued_prompts,
        undelivered_prompt_ids: &undelivered_prompt_ids,
        proposal_items: &proposal_items,
        todos: &todos,
    };
    if let Some(cached) = message_cache.get(session_id, &cache_key)? {
        return cached_refresh.apply(cached, &mut load_session).map(Some);
    }

    let pending_permissions = collect_pending_permission_cards(
        session_id,
        &session,
        main_permission_is_question,
        main_permission_request_id.as_deref(),
        main_permission_data.as_ref(),
        loaders,
    )?;
    additional_cards.extend(pending_permissions.cards);

    let transcript_input = TranscriptInput {
        path: session.transcript_path.as_deref(),
        engine: session.engine,
        additions: parser::claude::ParserAdditions {
            session_id,
            parent: parent.as_ref(),
            pending_tool,
            user_marker: user_marker.as_deref(),
            queued_prompts: &queued_prompts,
            peer_out_messages: &peer_out_messages,
            proposals: &proposal_items,
            todos: &todos,
            additional_cards: &additional_cards,
        },
    };
    let pending_task_ids = session
        .pending_bg_task_ids
        .union(&session.pending_agent_task_ids)
        .cloned()
        .collect::<Vec<_>>();
    // An older page from before what refreshes read, such as one of a linked
    // message, must not grow or replace the parser they reuse.
    if session.engine == Engine::Claude
        && range.older_page_limit.is_some()
        && let Some(epoch) = range.requested_epoch
        && !cached_parser_covers_epoch(session_id, &transcript_input, epoch, message_cache)?
    {
        message_cache = &loaders.full_history_message_cache;
        // The request that opened the linked message may have left it here.
        if let Some(cached) = message_cache.get(session_id, &cache_key)? {
            return cached_refresh.apply(cached, &mut load_session).map(Some);
        }
        range.require_full_history = true;
        range.older_page_limit = None;
    }
    let parsed = if range.requested_epoch.is_none() && !range.require_full_history {
        parse_initial_or_full(
            session_id,
            transcript_input,
            options.tail_window_limit,
            &pending_task_ids,
            cache_key.transcript_fingerprint.clone(),
            message_cache,
        )
    } else {
        parse_initial_or_full_for_range(
            session_id,
            transcript_input,
            options.tail_window_limit,
            &pending_task_ids,
            cache_key.transcript_fingerprint.clone(),
            message_cache,
            range,
        )
    }?;
    let (mut conversation, resolved_queued_prompt_ids, used_tail_window) = parsed;
    super::queued_prompt_delivery::apply_to_messages(
        &mut conversation.messages,
        &queued_prompts,
        &undelivered_prompt_ids,
        &resolved_queued_prompt_ids,
    );
    conversation.confirmed_queued_prompt_ids =
        confirmed_queued_prompt_message_ids(&queued_prompts, &resolved_queued_prompt_ids);
    let used_tail_window = used_tail_window || conversation.tail_window_start.is_some();
    cache::refresh_image_availability(&mut conversation);
    resolve_peer_session_titles(&mut conversation.messages, &mut load_session)?;
    let tail_window_start = conversation.tail_window_start;
    let recent_agent_files =
        filter_after_tail_window(&agent_files, tail_window_start, |file| file.created_at);
    let storage_root = if recent_agent_files
        .iter()
        .any(|file| file.mime_type.is_none())
    {
        (loaders.agent_file_storage_root)()
    } else {
        None
    };
    merge_stored_files(
        session_id,
        &recent_agent_files,
        storage_root.as_deref(),
        &mut conversation.messages,
    );
    super::answer_images::attach(session_id, &mut conversation);

    attach_question_request_if_present(
        &mut conversation.messages,
        main_permission_request_id.as_deref(),
        main_permission_data.as_ref(),
    );

    attach_permission_request_id(
        &mut conversation.messages,
        main_permission_request_id.as_deref(),
    );

    conversation.messages.extend(pending_permissions.questions);

    conversation.update_metadata();
    if used_tail_window {
        conversation.has_unanswered_proposal = proposals
            .iter()
            .any(|proposal| proposal.answer.is_none() && proposal.resolved_at.is_none());
    }
    conversation.initial_epoch = initial_epoch;

    conversation.pending_cards = super::pending_cards::own_pending_cards(
        session_id,
        &super::super::sessions::cached_session_display_name(&session),
        &conversation.messages,
        &proposal_items,
        &todos,
    );

    supplement_skill_suggestions(&mut conversation, &session, loaders);

    if options.mark_resolved_queued_prompts {
        cache::mark_resolved_queued_prompts(loaders, session_id, &resolved_queued_prompt_ids);
    }
    if !used_tail_window {
        message_cache.insert(
            session_id,
            cache_key,
            conversation.clone(),
            resolved_queued_prompt_ids,
        );
    }
    conversation
        .background_tasks
        .extend(loaders.background_tasks(session_id)?);
    Ok(Some(conversation))
}

fn confirmed_queued_prompt_message_ids(
    queued_prompts: &[WatchWebQueuedPrompt],
    newly_resolved_ids: &[i64],
) -> Vec<String> {
    let newly_resolved_ids = newly_resolved_ids.iter().copied().collect::<HashSet<_>>();
    queued_prompts
        .iter()
        .filter(|prompt| newly_resolved_ids.contains(&prompt.id))
        .filter_map(|prompt| prompt.message_id.clone())
        .collect()
}

fn supplement_skill_suggestions(
    conversation: &mut ConversationResponse,
    session: &Session,
    loaders: &RouteLoaders,
) {
    if conversation.skill_suggestions_from_transcript {
        return;
    }
    if !conversation.skill_suggestions_are_fallback && !conversation.skills.is_empty() {
        conversation.skill_suggestions_from_transcript = true;
        return;
    }
    if conversation.skill_suggestions_are_fallback {
        conversation.skills.clear();
        conversation.skill_suggestions_are_fallback = false;
    }

    let codex_home = crate::shared::dirs::codex_home_dir();
    match super::skill_suggestions::cached_skill_listing_for_session(
        session,
        loaders,
        codex_home.as_deref(),
    ) {
        Ok(Some(skills)) => {
            conversation.skills = skills;
            conversation.skill_suggestions_from_transcript = true;
            return;
        }
        Ok(None) => {}
        Err(error) => tracing::warn!(%error, "failed to inspect current transcript skill listing"),
    }

    match super::skill_suggestions::find_from_recent_sessions(
        session.engine,
        Some(&session.cwd),
        Some(&session.session_id),
        loaders,
    ) {
        Ok(skills) if !skills.is_empty() => {
            conversation.skills = skills;
            conversation.skill_suggestions_are_fallback = true;
        }
        Ok(_) => {}
        Err(error) => {
            tracing::warn!(%error, "failed to load sessions for skill suggestions");
        }
    }
}

fn attach_permission_request_id(messages: &mut [ChatItem], request_id: Option<&str>) {
    let Some(request_id) = request_id else {
        return;
    };
    for message in messages {
        if let ChatItem::Permission {
            request_id: current,
            ..
        }
        | ChatItem::PermissionWithThinking {
            request_id: current,
            ..
        } = message
            && current.is_none()
        {
            *current = Some(request_id.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::io::Write;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use chrono::{TimeZone, Utc};
    use indoc::formatdoc;
    use rstest::rstest;
    use serde_json::json;

    use super::load_conversation_with_queued_prompts;
    use crate::commands::agent::store::{
        PermissionRequestData, WatchWebQueuedAttachment, WatchWebQueuedPrompt,
    };
    use crate::commands::agent::types::{Engine, MAIN_THREAD_AGENT_KEY, Session};
    use crate::commands::agent::watch_web::messages::{ChatItem, RouteLoaders, UserContentPart};

    #[rstest]
    #[case::skips_process_lookups_when_no_unresolved_prompt_has_a_pid(None, false, None, 0, 0)]
    #[case::resolves_a_prompt_whose_marker_reached_the_transcript_even_after_exit(
        Some(4242),
        true,
        Some("watch-web-launch:fixture-launch"),
        1,
        1
    )]
    fn queued_prompt_resolution_and_process_lookup_cases(
        #[case] receiver_pid: Option<u32>,
        #[case] transcript_contains_prompt: bool,
        #[case] expected_confirmed_prompt_id: Option<&str>,
        #[case] expected_current_pid_calls: usize,
        #[case] expected_process_liveness_calls: usize,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let message_id = "watch-web-launch:fixture-launch";
        let transcript_path = transcript_contains_prompt.then(|| {
            let path = directory.path().join("fixture-session.jsonl");
            let transcript = json!({
                "type": "user",
                "uuid": "fixture-user-message",
                "parentUuid": null,
                "origin": {"kind": "human"},
                "timestamp": "2026-06-01T12:05:00Z",
                "message": {"content": formatdoc! {"
                    Inspect this image.

                    Attached file(s):
                    - /fixture/upload/image.png
                    <!-- armyknife-queued-prompt-id:{} -->

                    <session-context>
                    - Working directory: /fixture/project
                    - Branch: fixture-branch
                    - Base: fixture-base
                    - Parent working directory: /fixture
                    </session-context>
                ", message_id}},
            });
            std::fs::write(&path, format!("{transcript}\n")).unwrap();
            path
        });

        let mut session: Session = serde_json::from_value(json!({
            "session_id": "fixture-session",
            "cwd": "/fixture/project",
            "status": "ended",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_message": null,
        }))
        .unwrap();
        session.engine = Engine::Claude;
        session.transcript_path = transcript_path;
        let queued_prompt = WatchWebQueuedPrompt {
            id: 12,
            message_id: Some(message_id.to_owned()),
            content: "Inspect this image.".to_owned(),
            action_event_kind: None,
            action_event_data: None,
            attachments: vec![WatchWebQueuedAttachment::Image {
                source: "/api/images/fixture.png".to_owned(),
                path: None,
            }],
            resolved: false,
            receiver_pid,
            sent_at: Utc.with_ymd_and_hms(2026, 6, 1, 12, 5, 0).single().unwrap(),
            hold: None,
        };
        let current_pid_calls = Arc::new(AtomicUsize::new(0));
        let process_liveness_calls = Arc::new(AtomicUsize::new(0));
        let current_pid_calls_for_loader = current_pid_calls.clone();
        let process_liveness_calls_for_loader = process_liveness_calls.clone();
        let loaders = RouteLoaders::new(
            move |_| Ok(vec![queued_prompt.clone()]),
            |_| Ok(Vec::new()),
            |_, _| Ok(()),
            |_| Ok(Vec::new()),
        )
        .with_process_liveness_loaders(
            move |_| {
                current_pid_calls_for_loader.fetch_add(1, Ordering::SeqCst);
                None
            },
            move |_| {
                process_liveness_calls_for_loader.fetch_add(1, Ordering::SeqCst);
                false
            },
        );

        let conversation = load_conversation_with_queued_prompts(
            "fixture-session",
            |id| Ok((id == "fixture-session").then(|| session.clone())),
            |_| Ok(None),
            &loaders,
        )
        .unwrap()
        .unwrap();
        let expected_message = if expected_confirmed_prompt_id.is_some() {
            ChatItem::UserWithContent {
                id: Some("fixture-user-message".to_owned()),
                content: vec![
                    UserContentPart::Text {
                        text: "Inspect this image.".to_owned(),
                    },
                    UserContentPart::Image {
                        source: "/api/images/fixture.png".to_owned(),
                        available: false,
                    },
                ],
                from: None,
                timestamp: Some("2026-06-01T12:05:00+00:00".to_owned()),
                rewind_id: Some("fixture-user-message".to_owned()),
                queued_prompt_id: Some(message_id.to_owned()),
            }
        } else {
            ChatItem::QueuedUser {
                content: vec![
                    UserContentPart::Text {
                        text: "Inspect this image.".to_owned(),
                    },
                    UserContentPart::Image {
                        source: "/api/images/fixture.png".to_owned(),
                        available: false,
                    },
                ],
                queued_prompt_id: Some(message_id.to_owned()),
                undelivered: false,
                when_idle: false,
                from: None,
                timestamp: Some("2026-06-01T12:05:00+00:00".to_owned()),
            }
        };

        assert_eq!(
            (
                conversation.confirmed_queued_prompt_ids,
                conversation.messages,
                current_pid_calls.load(Ordering::SeqCst),
                process_liveness_calls.load(Ordering::SeqCst),
            ),
            (
                expected_confirmed_prompt_id
                    .map(str::to_owned)
                    .into_iter()
                    .collect(),
                vec![expected_message],
                expected_current_pid_calls,
                expected_process_liveness_calls,
            ),
        );
    }

    #[test]
    fn conversation_load_attaches_request_id_to_grouped_thinking_permission() {
        let directory = tempfile::tempdir().unwrap();
        let transcript_path = directory.path().join("fixture-session.jsonl");
        let records = [
            json!({
                "type": "assistant",
                "thinkingDurationMs": 63,
                "message": {
                    "content": [{
                        "type": "thinking",
                        "thinking": "Review the fictional request.",
                    }],
                },
            }),
            json!({
                "type": "assistant",
                "message": {
                    "content": [{
                        "type": "tool_use",
                        "id": "fixture-pending-tool-id",
                        "name": "Bash",
                        "input": {"command": "echo awaiting approval"},
                    }],
                },
            }),
        ];
        let mut transcript_file = std::fs::File::create(&transcript_path).unwrap();
        for record in records {
            writeln!(transcript_file, "{record}").unwrap();
        }

        let mut session: Session = serde_json::from_value(json!({
            "session_id": "fixture-session",
            "cwd": "/fixture/project",
            "status": "ended",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_message": null,
        }))
        .unwrap();
        session.engine = Engine::Claude;
        session.transcript_path = Some(transcript_path);
        session.pending_permission_agent_ids = BTreeSet::from([MAIN_THREAD_AGENT_KEY.to_string()]);
        session.pending_permission_request_ids = BTreeMap::from([(
            MAIN_THREAD_AGENT_KEY.to_string(),
            "permission-request-fixture".to_string(),
        )]);

        let loaders = RouteLoaders::new(
            |_| Ok(Vec::new()),
            |_| Ok(Vec::new()),
            |_, _| Ok(()),
            |_| Ok(Vec::new()),
        )
        .with_permission_request_data_loader(|_, _| {
            Ok(Some(PermissionRequestData {
                tool_name: Some("Bash".to_string()),
                tool_input: json!({"command": "echo awaiting approval"}),
                pending: true,
            }))
        });
        let conversation = load_conversation_with_queued_prompts(
            "fixture-session",
            |id| Ok((id == "fixture-session").then(|| session.clone())),
            |_| Ok(None),
            &loaders,
        )
        .unwrap()
        .unwrap();

        assert_eq!(
            serde_json::to_value(conversation.messages).unwrap(),
            json!([{
                "type": "permission",
                "requestId": "permission-request-fixture",
                "tool": "Bash",
                "description": "",
                "command": "echo awaiting approval",
                "items": [
                    {
                        "type": "thinking",
                        "text": "Review the fictional request.",
                        "thinkingDurationMs": 63,
                    },
                    {
                        "type": "tool_use",
                        "tool": "Bash",
                        "failed": false,
                    },
                ],
            }]),
        );
    }
}
