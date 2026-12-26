use anyhow::Result;
use std::time::Instant;

use super::super::cache::{
    IncrementalTranscriptParser, MessageCache, TailWindowParserState, TranscriptFingerprint,
};
use super::super::items::is_pending_card;
use super::super::log_tail_window_fallback;
use super::super::parser;
use super::super::parser::cards::filter_additional_cards_after_tail_window;
use super::super::proposals::ProposalItem;
use super::super::{ConversationResponse, Engine, TranscriptInput, open_seekable_transcript};
use super::{TranscriptRangeContext, cached_tail_window_message_limit, render_claude_parser};
use crate::commands::agent::store::{AgentTodo, WatchWebPromptEventData};

/// Whether the parser that refreshes reuse already reads back to `epoch`.
pub(in crate::commands::agent::watch_web::messages) fn cached_parser_covers_epoch(
    session_id: &str,
    input: &TranscriptInput<'_>,
    epoch: &str,
    cache: &MessageCache,
) -> Result<bool> {
    let parser_slot = cache.transcript_parser_slot(session_id);
    let cached = parser_slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Ok(
        match cached
            .as_ref()
            .map(|entry| (&entry.parser, &entry.tail_window))
        {
            Some((IncrementalTranscriptParser::Claude(parser), Some(state))) => {
                render_tail_window_parser(parser, state, input)?
                    .0
                    .epoch_anchor_is_present(epoch)
            }
            // A parser without a tail window holds the whole conversation.
            Some((IncrementalTranscriptParser::Claude(_), None)) => true,
            _ => false,
        },
    )
}

pub(in crate::commands::agent::watch_web::messages) fn parse_initial_or_full<'a>(
    session_id: &str,
    input: TranscriptInput<'a>,
    tail_window_limit: Option<usize>,
    pending_task_ids: &[String],
    fingerprint: Option<TranscriptFingerprint>,
    cache: &MessageCache,
) -> Result<(ConversationResponse, Vec<i64>, bool)> {
    parse_initial_or_full_for_range(
        session_id,
        input,
        tail_window_limit,
        pending_task_ids,
        fingerprint,
        cache,
        TranscriptRangeContext::default(),
    )
}

pub(in crate::commands::agent::watch_web::messages) fn parse_initial_or_full_for_range<'a>(
    session_id: &str,
    input: TranscriptInput<'a>,
    tail_window_limit: Option<usize>,
    pending_task_ids: &[String],
    fingerprint: Option<TranscriptFingerprint>,
    cache: &MessageCache,
    range: TranscriptRangeContext<'_>,
) -> Result<(ConversationResponse, Vec<i64>, bool)> {
    let tail_window_started = Instant::now();
    let tail_length = fingerprint
        .as_ref()
        .filter(|fingerprint| !fingerprint.is_compressed())
        .map(TranscriptFingerprint::len);
    let tail_result = match (tail_window_limit, tail_length) {
        (Some(limit), Some(file_length)) => {
            parse_session_transcript_tail_window(&input, limit, pending_task_ids, file_length)
                .map(|parsed| parsed.map(|tail| InitialTranscriptParse::Tail(Box::new(tail))))
        }
        (None, Some(file_length)) if range.older_page_limit.is_some() => {
            parse_older_page_tail_window(
                session_id,
                &input,
                pending_task_ids,
                file_length,
                range,
                cache,
            )
            .map(|parsed| parsed.map(|tail| InitialTranscriptParse::Tail(Box::new(tail))))
        }
        _ => Ok(None),
    };
    let parse_full = || {
        let range = TranscriptRangeContext {
            require_full_history: range.require_full_history || range.older_page_limit.is_some(),
            ..range
        };
        let result = if range.requested_epoch.is_none() && !range.require_full_history {
            super::parse_session_transcript_incrementally(
                session_id,
                input,
                fingerprint.clone(),
                pending_task_ids,
                cache,
            )
        } else {
            super::parse_session_transcript_incrementally_for_range(
                session_id,
                input,
                fingerprint.clone(),
                pending_task_ids,
                cache,
                range,
            )
        };
        result.map(|full| InitialTranscriptParse::Full(Box::new(full)))
    };
    let (parsed, used_tail_window) =
        parse_tail_window_or_full(tail_result, tail_window_started.elapsed(), parse_full)?;
    match parsed {
        InitialTranscriptParse::Tail(tail) => {
            let tail = *tail;
            if let Err(error) = super::cache_tail_window_parser(
                session_id,
                tail.parser,
                tail.state,
                fingerprint,
                cache,
            ) {
                tracing::warn!(session_id, %error, "failed to cache initial tail-window parser");
            }
            Ok((
                tail.conversation,
                tail.resolved_queued_prompt_ids,
                used_tail_window,
            ))
        }
        InitialTranscriptParse::Full(full) => {
            let (conversation, resolved_ids) = *full;
            Ok((conversation, resolved_ids, used_tail_window))
        }
    }
}

pub(super) enum TailWindowRebuild {
    Rebuilt(Box<TailWindowParse>),
    AnchorMissing,
    Unavailable,
}

pub(super) fn rebuild_tail_window_parser(
    input: &TranscriptInput<'_>,
    pending_task_ids: &[String],
    fingerprint: &TranscriptFingerprint,
    range: TranscriptRangeContext<'_>,
    message_limit: usize,
) -> Result<TailWindowRebuild> {
    let started = Instant::now();
    let tail = match parse_session_transcript_tail_window(
        input,
        message_limit,
        pending_task_ids,
        fingerprint.len(),
    ) {
        Ok(Some(tail)) => tail,
        Ok(None) => return Ok(TailWindowRebuild::Unavailable),
        Err(error) if contains_io_error(&error) => {
            super::super::log_tail_window_fallback(started, "tail_window_read_error");
            return Ok(TailWindowRebuild::Unavailable);
        }
        Err(error) => return Err(error),
    };
    if range
        .requested_epoch
        .is_some_and(|epoch| !tail.conversation.epoch_anchor_is_present(epoch))
    {
        return Ok(TailWindowRebuild::AnchorMissing);
    }
    Ok(TailWindowRebuild::Rebuilt(Box::new(tail)))
}

fn parse_older_page_tail_window(
    session_id: &str,
    input: &TranscriptInput<'_>,
    pending_task_ids: &[String],
    file_length: u64,
    range: TranscriptRangeContext<'_>,
    cache: &MessageCache,
) -> Result<Option<TailWindowParse>> {
    let (Some(epoch), Some(page_limit), Some(cached_limit)) = (
        range.requested_epoch,
        range.older_page_limit,
        cached_tail_window_message_limit(session_id, cache),
    ) else {
        return Ok(None);
    };
    if page_limit == 0 {
        return Ok(None);
    }

    let Some(mut message_limit) = cached_limit.checked_add(page_limit) else {
        return Ok(None);
    };
    let mut increment = page_limit;
    loop {
        let Some(tail) = parse_session_transcript_tail_window(
            input,
            message_limit,
            pending_task_ids,
            file_length,
        )?
        else {
            return Ok(None);
        };
        if tail.conversation.has_older_epoch_page(epoch, page_limit) {
            return Ok(Some(tail));
        }
        let Some(next_increment) = increment.checked_mul(2) else {
            return Ok(None);
        };
        let Some(next_limit) = message_limit.checked_add(next_increment) else {
            return Ok(None);
        };
        increment = next_increment;
        message_limit = next_limit;
    }
}

enum InitialTranscriptParse {
    Tail(Box<TailWindowParse>),
    Full(Box<(ConversationResponse, Vec<i64>)>),
}

fn parse_tail_window_or_full<T>(
    tail_result: Result<Option<T>>,
    tail_window_elapsed: std::time::Duration,
    full_parse: impl FnOnce() -> Result<T>,
) -> Result<(T, bool)> {
    match tail_result {
        Ok(Some(tail_result)) => Ok((tail_result, true)),
        Ok(None) => full_parse().map(|result| (result, false)),
        Err(error) if contains_io_error(&error) => {
            tracing::warn!(
                error = %error,
                reason = "tail_window_read_error",
                elapsed_ms = tail_window_elapsed.as_millis(),
                "failed to read transcript tail window; falling back to full parse"
            );
            full_parse().map(|result| (result, false))
        }
        Err(error) => Err(error),
    }
}

fn contains_io_error(error: &anyhow::Error) -> bool {
    error
        .chain()
        .any(|cause| cause.downcast_ref::<std::io::Error>().is_some())
}

pub(in crate::commands::agent::watch_web::messages) fn filter_after_tail_window<T: Clone>(
    records: &[T],
    cutoff: Option<chrono::DateTime<chrono::Utc>>,
    created_at: impl Fn(&T) -> chrono::DateTime<chrono::Utc>,
) -> Vec<T> {
    records
        .iter()
        .filter(|record| {
            cutoff
                .as_ref()
                .is_none_or(|cutoff| created_at(record) >= *cutoff)
        })
        .cloned()
        .collect()
}

pub(in crate::commands::agent::watch_web::messages) fn parse_session_transcript_tail_window(
    input: &TranscriptInput<'_>,
    message_limit: usize,
    pending_task_ids: &[String],
    file_length: u64,
) -> Result<Option<TailWindowParse>> {
    let started = Instant::now();
    if input.engine != Engine::Claude
        || input
            .path
            .and_then(|path| path.extension())
            .and_then(|extension| extension.to_str())
            == Some("zst")
    {
        log_tail_window_fallback(started, "tail_window_unsupported_for_transcript");
        return Ok(None);
    }
    let reader = input
        .path
        .map(open_seekable_transcript)
        .transpose()?
        .flatten()
        .unwrap_or_else(|| Box::new(std::io::Cursor::new(Vec::new())));
    let image_directory = super::super::super::image_attachments::storage_directory().ok();
    let parser = parser::claude::IncrementalClaudeParser::new_tail_window_with_length(
        reader,
        image_directory.as_deref(),
        message_limit,
        pending_task_ids,
        file_length,
    )?;
    let Some(parser) = parser else {
        return Ok(None);
    };
    let Some(cutoff) = parser.tail_window_start() else {
        log_tail_window_fallback(started, "tail_window_start_unavailable");
        return Ok(None);
    };
    let Some(prior_resolved_ids) = resolve_queued_prompt_ids_before_window(
        input.path,
        parser.tail_window_start_offset().unwrap_or_default(),
        input.additions.queued_prompts,
        cutoff,
        input.additions.user_marker,
        &parser,
    )?
    else {
        log_tail_window_fallback(started, "queued_prompt_state_unavailable");
        return Ok(None);
    };
    let state = TailWindowParserState {
        cutoff,
        prior_resolved_ids,
        message_limit,
    };
    let (conversation, resolved_ids) = render_tail_window_parser(&parser, &state, input)?;
    // Branch filtering can leave older visible messages outside the selected suffix.
    if conversation.messages.len() < message_limit {
        return Ok(None);
    }
    Ok(Some(TailWindowParse {
        conversation,
        resolved_queued_prompt_ids: resolved_ids,
        parser,
        state,
    }))
}

pub(super) struct TailWindowParse {
    pub(super) conversation: ConversationResponse,
    pub(super) resolved_queued_prompt_ids: Vec<i64>,
    pub(super) parser: parser::claude::IncrementalClaudeParser,
    pub(super) state: TailWindowParserState,
}

pub(super) fn render_tail_window_parser(
    parser: &parser::claude::IncrementalClaudeParser,
    state: &TailWindowParserState,
    input: &TranscriptInput<'_>,
) -> Result<(ConversationResponse, Vec<i64>)> {
    let proposals = filter_proposals_after_tail_window(input.additions.proposals, state.cutoff);
    let todos = filter_todos_after_tail_window(input.additions.todos, state.cutoff);
    let peer_out_messages = input
        .additions
        .peer_out_messages
        .iter()
        .filter(|message| message.sent_at >= state.cutoff)
        .cloned()
        .collect::<Vec<_>>();
    let additional_cards =
        filter_additional_cards_after_tail_window(input.additions.additional_cards, state.cutoff);
    let prior_resolved = state
        .prior_resolved_ids
        .iter()
        .copied()
        .collect::<std::collections::HashSet<_>>();
    let queued_prompts = input
        .additions
        .queued_prompts
        .iter()
        .filter(|prompt| {
            !prior_resolved.contains(&prompt.id)
                && !matches!(
                    &prompt.action_event_data,
                    Some(WatchWebPromptEventData::LaterUntilDone(event))
                        if event.recorded_without_delivery && event.set_at < state.cutoff
                )
        })
        .cloned()
        .collect::<Vec<_>>();
    let tail_input = TranscriptInput {
        path: input.path,
        engine: input.engine,
        additions: parser::claude::ParserAdditions {
            proposals: &proposals,
            todos: &todos,
            peer_out_messages: &peer_out_messages,
            additional_cards: &additional_cards,
            queued_prompts: &queued_prompts,
            ..input.additions
        },
    };
    let mut result = render_claude_parser(parser, &tail_input)?;
    result.1.extend(state.prior_resolved_ids.iter().copied());
    result.1.sort_unstable();
    result.1.dedup();
    result.0.tail_window_start = Some(state.cutoff);
    Ok(result)
}

fn filter_proposals_after_tail_window(
    proposals: &[ProposalItem],
    cutoff: chrono::DateTime<chrono::Utc>,
) -> Vec<ProposalItem> {
    proposals
        .iter()
        .filter(|proposal| is_pending_card(&proposal.item) || proposal.created_at >= cutoff)
        .cloned()
        .collect()
}

fn filter_todos_after_tail_window(
    todos: &[AgentTodo],
    cutoff: chrono::DateTime<chrono::Utc>,
) -> Vec<AgentTodo> {
    todos
        .iter()
        .filter(|todo| {
            is_pending_card(&super::super::pending_cards::todo_chat_item(
                (*todo).clone(),
            )) || todo.created_at >= cutoff
        })
        .cloned()
        .collect()
}

fn resolve_queued_prompt_ids_before_window(
    path: Option<&std::path::Path>,
    window_start: u64,
    queued_prompts: &[crate::commands::agent::store::WatchWebQueuedPrompt],
    cutoff: chrono::DateTime<chrono::Utc>,
    user_marker: Option<&str>,
    parser: &parser::claude::IncrementalClaudeParser,
) -> Result<Option<Vec<i64>>> {
    let Some(path) = path else {
        return Ok(Some(Vec::new()));
    };
    let unresolved_prompts = queued_prompts
        .iter()
        .filter(|prompt| !prompt.resolved && !prompt.is_held_back() && prompt.sent_at < cutoff)
        .cloned()
        .collect::<Vec<_>>();
    if unresolved_prompts.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let Some(mut reader) = open_seekable_transcript(path)? else {
        return Ok(Some(Vec::new()));
    };
    let Some(prior_resolved_ids) = parser.resolve_queued_prompt_ids_before_window(
        &mut reader,
        window_start,
        &unresolved_prompts,
        user_marker,
    )?
    else {
        return Ok(None);
    };
    Ok(Some(prior_resolved_ids))
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};

    use super::{TailWindowParserState, parse_tail_window_or_full, render_tail_window_parser};
    use crate::commands::agent::proposal::{ProposalAnswer, ProposalOption};
    use crate::commands::agent::store::{
        AgentTodo, TodoResolution, WatchWebActionEventData, WatchWebActionEventKind,
        WatchWebPromptEventData, WatchWebQueuedPrompt, WatchWebWaitTarget, WatchWebWaitTargetKind,
    };
    use crate::commands::agent::types::Engine;
    use crate::commands::agent::watch_web::messages::parser::claude::{
        IncrementalClaudeParser, ParserAdditions,
    };
    use crate::commands::agent::watch_web::messages::proposals::ProposalItem;
    use crate::commands::agent::watch_web::messages::{
        ChatItem, ConversationResponse, EventKind, TranscriptInput,
    };
    use indoc::indoc;
    use std::io::Cursor;

    fn timestamp(value: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(value)
            .expect("test timestamp should parse")
            .with_timezone(&Utc)
    }

    fn undelivered_later_event(id: i64, set_at: DateTime<Utc>) -> WatchWebQueuedPrompt {
        let target = WatchWebWaitTarget {
            id: "fixture-task-id".to_owned(),
            kind: WatchWebWaitTargetKind::TqTask,
            reference: "fixture-task-id".to_owned(),
            title: "Fixture task".to_owned(),
            url: None,
            state: "waiting".to_owned(),
            condition: None,
        };
        WatchWebQueuedPrompt {
            id,
            message_id: Some(format!("armyknife-action:fixture-{id}")),
            content: "Later until Fixture task".to_owned(),
            action_event_kind: Some(WatchWebActionEventKind::LaterUntilDone),
            action_event_data: Some(WatchWebPromptEventData::LaterUntilDone(
                WatchWebActionEventData {
                    targets: vec![target],
                    set_at,
                    attempted_question_request_ids: Vec::new(),
                    sent_question_request_ids: Vec::new(),
                    recorded_without_delivery: true,
                },
            )),
            attachments: Vec::new(),
            resolved: true,
            receiver_pid: None,
            sent_at: set_at,
            hold: None,
        }
    }

    #[test]
    fn tail_window_io_error_falls_back_to_full_parse() {
        let full_result = ("full transcript".to_owned(), vec![3, 7]);
        let actual = parse_tail_window_or_full::<(String, Vec<i64>)>(
            Err(std::io::Error::other("fixture read failure").into()),
            std::time::Duration::ZERO,
            || Ok(full_result.clone()),
        )
        .unwrap();

        assert_eq!(actual, (full_result, false));
    }

    #[test]
    fn tail_window_keeps_pending_cards_and_recent_cards_registered_after_cutoff() {
        let transcript = indoc! {r#"
            {"uuid":"fixture-before","parentUuid":null,"timestamp":"2026-06-01T11:59:00Z","type":"assistant","message":{"content":[{"type":"text","text":"Before"}]}}
            {"uuid":"fixture-after","parentUuid":"fixture-before","timestamp":"2026-06-01T12:01:00Z","type":"assistant","message":{"content":[{"type":"text","text":"After"}]}}
        "#};
        let parser = IncrementalClaudeParser::new(Cursor::new(transcript), None)
            .expect("Claude transcript should parse");
        let cutoff = timestamp("2026-06-01T12:00:00Z");
        let proposals = [
            ProposalItem {
                seq: 1,
                created_at: timestamp("2026-06-01T11:59:56Z"),
                item: ChatItem::Proposal {
                    seq: 1,
                    title: "An old resolved proposal".to_string(),
                    summary: None,
                    options: Vec::new(),
                    answer: None,
                    resolved: true,
                    resolution: None,
                    session_ended_at: None,
                    comment: None,
                },
            },
            ProposalItem {
                seq: 2,
                created_at: timestamp("2026-06-01T11:59:56Z"),
                item: ChatItem::Proposal {
                    seq: 2,
                    title: "A recently resolved proposal".to_string(),
                    summary: None,
                    options: Vec::new(),
                    answer: Some(ProposalAnswer {
                        choice: Some(0),
                        comment: None,
                    }),
                    resolved: true,
                    resolution: None,
                    session_ended_at: None,
                    comment: None,
                },
            },
            ProposalItem {
                seq: 4,
                created_at: timestamp("2026-06-01T12:00:01Z"),
                item: ChatItem::Proposal {
                    seq: 4,
                    title: "A recent proposal".to_string(),
                    summary: None,
                    options: Vec::new(),
                    answer: Some(ProposalAnswer {
                        choice: Some(0),
                        comment: None,
                    }),
                    resolved: true,
                    resolution: None,
                    session_ended_at: None,
                    comment: None,
                },
            },
            ProposalItem {
                seq: 3,
                created_at: timestamp("2026-06-01T11:59:57Z"),
                item: ChatItem::Proposal {
                    seq: 3,
                    title: "A pending proposal".to_string(),
                    summary: None,
                    options: vec![ProposalOption {
                        label: "Option A".to_string(),
                        description: None,
                        pros: Vec::new(),
                        cons: Vec::new(),
                        recommended: false,
                    }],
                    answer: None,
                    resolved: false,
                    resolution: None,
                    session_ended_at: None,
                    comment: None,
                },
            },
        ];
        let todos = [
            AgentTodo {
                session_id: "fixture-session".to_string(),
                seq: 1,
                title: "An old incomplete todo".to_string(),
                detail: None,
                folded: false,
                added_folded: false,
                created_at: timestamp("2026-06-01T11:59:58Z"),
                completed_at: None,
                resolution: None,
                withdrawal_reason: None,
                comment: None,
            },
            AgentTodo {
                session_id: "fixture-session".to_string(),
                seq: 2,
                title: "An old completed todo".to_string(),
                detail: None,
                folded: false,
                added_folded: false,
                created_at: timestamp("2026-06-01T11:59:57Z"),
                completed_at: Some(timestamp("2026-06-01T11:59:59Z")),
                resolution: Some(TodoResolution::Completed),
                withdrawal_reason: None,
                comment: None,
            },
            AgentTodo {
                session_id: "fixture-session".to_string(),
                seq: 3,
                title: "A recently completed todo".to_string(),
                detail: None,
                folded: false,
                added_folded: false,
                created_at: timestamp("2026-06-01T12:00:03Z"),
                completed_at: Some(timestamp("2026-06-01T12:00:04Z")),
                resolution: Some(TodoResolution::Completed),
                withdrawal_reason: None,
                comment: None,
            },
            AgentTodo {
                session_id: "fixture-session".to_string(),
                seq: 4,
                title: "An old todo completed recently".to_string(),
                detail: None,
                folded: false,
                added_folded: false,
                created_at: timestamp("2026-06-01T11:59:56Z"),
                completed_at: Some(timestamp("2026-06-01T12:00:04Z")),
                resolution: Some(TodoResolution::Completed),
                withdrawal_reason: None,
                comment: None,
            },
        ];
        let additions = ParserAdditions {
            session_id: "fixture-session",
            parent: None,
            pending_tool: None,
            user_marker: None,
            queued_prompts: &[],
            peer_out_messages: &[],
            proposals: &proposals,
            todos: &todos,
            additional_cards: &[],
        };
        let input = TranscriptInput {
            path: None,
            engine: Engine::Claude,
            additions,
        };
        let state = TailWindowParserState {
            cutoff,
            prior_resolved_ids: Vec::new(),
            message_limit: 2,
        };
        let (conversation, resolved_ids) =
            render_tail_window_parser(&parser, &state, &input).expect("tail window should render");

        assert_eq!(
            (conversation, resolved_ids),
            (
                ConversationResponse {
                    messages: vec![
                        ChatItem::Assistant {
                            id: Some("fixture-before".to_string()),
                            text: "Before".to_string(),
                            timestamp: Some("2026-06-01T11:59:00+00:00".to_string()),
                        },
                        proposals[2].item.clone(),
                        ChatItem::Todo {
                            seq: 3,
                            title: "A recently completed todo".to_string(),
                            detail: None,
                            folded: false,
                            added_folded: false,
                            completed: true,
                            resolution: Some(TodoResolution::Completed),
                            session_ended_at: None,
                            comment: None,
                        },
                        ChatItem::Assistant {
                            id: Some("fixture-after".to_string()),
                            text: "After".to_string(),
                            timestamp: Some("2026-06-01T12:01:00+00:00".to_string()),
                        },
                        proposals[3].item.clone(),
                        ChatItem::Todo {
                            seq: 1,
                            title: "An old incomplete todo".to_string(),
                            detail: None,
                            folded: false,
                            added_folded: false,
                            completed: false,
                            resolution: None,
                            session_ended_at: None,
                            comment: None,
                        },
                    ],
                    tail_window_start: Some(cutoff),
                    ..ConversationResponse::default()
                },
                Vec::new(),
            ),
        );
    }

    #[test]
    fn tail_window_omits_undelivered_later_events_before_its_cutoff() {
        let transcript = indoc! {r#"
            {"uuid":"fixture-before","parentUuid":null,"timestamp":"2026-06-01T11:59:00Z","type":"assistant","message":{"content":[{"type":"text","text":"Before"}]}}
            {"uuid":"fixture-after","parentUuid":"fixture-before","timestamp":"2026-06-01T12:01:00Z","type":"assistant","message":{"content":[{"type":"text","text":"After"}]}}
        "#};
        let parser = IncrementalClaudeParser::new(Cursor::new(transcript), None)
            .expect("Claude transcript should parse");
        let cutoff = timestamp("2026-06-01T12:00:00Z");
        let old_event = undelivered_later_event(1, timestamp("2026-06-01T11:59:59Z"));
        let recent_event = undelivered_later_event(2, timestamp("2026-06-01T12:00:01Z"));
        let queued_prompts = [old_event, recent_event];
        let input = TranscriptInput {
            path: None,
            engine: Engine::Claude,
            additions: ParserAdditions {
                session_id: "fixture-session",
                parent: None,
                pending_tool: None,
                user_marker: None,
                queued_prompts: &queued_prompts,
                peer_out_messages: &[],
                proposals: &[],
                todos: &[],
                additional_cards: &[],
            },
        };
        let state = TailWindowParserState {
            cutoff,
            prior_resolved_ids: Vec::new(),
            message_limit: 2,
        };

        let (conversation, resolved_ids) =
            render_tail_window_parser(&parser, &state, &input).expect("tail window should render");
        let event_time = timestamp("2026-06-01T12:00:01Z").to_rfc3339();

        assert_eq!(
            (conversation, resolved_ids),
            (
                ConversationResponse {
                    messages: vec![
                        ChatItem::Assistant {
                            id: Some("fixture-before".to_owned()),
                            text: "Before".to_owned(),
                            timestamp: Some("2026-06-01T11:59:00+00:00".to_owned()),
                        },
                        ChatItem::LaterUntilDoneEvent {
                            kind: EventKind::Armyknife,
                            text: "Later until Fixture task".to_owned(),
                            failed: false,
                            timestamp: Some(event_time.clone()),
                            targets: vec![WatchWebWaitTarget {
                                id: "fixture-task-id".to_owned(),
                                kind: WatchWebWaitTargetKind::TqTask,
                                reference: "fixture-task-id".to_owned(),
                                title: "Fixture task".to_owned(),
                                url: None,
                                state: "waiting".to_owned(),
                                condition: None,
                            }],
                            set_at: event_time,
                        },
                        ChatItem::Assistant {
                            id: Some("fixture-after".to_owned()),
                            text: "After".to_owned(),
                            timestamp: Some("2026-06-01T12:01:00+00:00".to_owned()),
                        },
                    ],
                    tail_window_start: Some(cutoff),
                    ..ConversationResponse::default()
                },
                Vec::new(),
            ),
        );
    }
}
