//! `clock.sleep` calls, which the conversation shows as rests.

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::Value;

use super::super::super::{Rest, RestPeriod};
use super::tool_failure::codex_tool_output;
use super::{CodexEffect, CodexParserState};

pub(super) fn sleep_rest(started_at: Option<DateTime<Utc>>, input: Option<&Value>) -> Option<Rest> {
    let since = started_at?;
    let duration_ms = input?.get("duration_ms")?.as_i64()?;
    let until = since.checked_add_signed(TimeDelta::try_milliseconds(duration_ms)?)?;
    Some(Rest {
        since: since.to_rfc3339(),
        until: until.to_rfc3339(),
    })
}

/// Returns `None` unless the output has a form Codex writes for a sleep that started.
pub(super) fn ended_rest(
    rest: &Rest,
    result: &Value,
    ended_at: Option<DateTime<Utc>>,
) -> Option<RestPeriod> {
    let output = codex_tool_output(result)?;
    let interrupted = output.starts_with("aborted by user after");
    if !interrupted && !output.starts_with("Wall time:") {
        return None;
    }
    let since = rest.since.clone();
    Some(match ended_at.map(|at| at.to_rfc3339()) {
        Some(ended_at) if interrupted => RestPeriod::Interrupted { since, ended_at },
        Some(ended_at) => RestPeriod::Completed { since, ended_at },
        None => RestPeriod::CutOff { since },
    })
}

/// A rest whose turn ended without an output. `aborted_at` is set when the user stopped the turn.
pub(super) fn unanswered_rest(rest: &Rest, aborted_at: Option<DateTime<Utc>>) -> RestPeriod {
    let since = rest.since.clone();
    match aborted_at {
        Some(at) => RestPeriod::Interrupted {
            since,
            ended_at: at.to_rfc3339(),
        },
        None => RestPeriod::CutOff { since },
    }
}

impl CodexParserState {
    /// Closes the rests that earlier turns left open, where their calls were made. Returns whether
    /// there were any.
    pub(super) fn cut_off_earlier_rests(&mut self) -> bool {
        let Some(turn_id) = self.current_turn_id.as_ref() else {
            return false;
        };
        let events = &mut self.events;
        let pending_count = self.pending_tool_calls.len();
        self.pending_tool_calls.retain(|pending| {
            let Some(rest) = pending
                .rest
                .as_ref()
                .filter(|_| pending.turn_id.as_ref() != Some(turn_id))
            else {
                return true;
            };
            if let Some(event) = events.get_mut(pending.event_index) {
                event.effects.push(CodexEffect::Rest {
                    period: unanswered_rest(rest, None),
                    since: pending.started_at,
                });
            }
            false
        });
        self.pending_tool_calls.len() < pending_count
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use rstest::rstest;
    use serde_json::{Value, json};

    use super::super::parse;
    use crate::commands::agent::watch_web::messages::{
        ChatItem, Rest, RestPeriod, ToolFailure, ToolGroupItem, ToolOperation,
    };

    const TURN_ONE: &str = r#"{"type":"turn_context","payload":{"turn_id":"fixture-turn-one"}}"#;
    const TURN_TWO: &str = r#"{"type":"turn_context","payload":{"turn_id":"fixture-turn-two"}}"#;
    const EXEC: &str = r#"{"timestamp":"2026-01-02T02:59:00Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-exec","name":"exec","input":"printf sample"}}"#;
    const EXEC_DONE: &str = r#"{"timestamp":"2026-01-02T02:59:01Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"fixture-exec","output":"sample"}}"#;
    const SLEEP: &str = r#"{"timestamp":"2026-01-02T03:00:00Z","type":"response_item","payload":{"type":"function_call","call_id":"fixture-sleep","namespace":"clock","name":"sleep","arguments":"{\"duration_ms\":1800000}"}}"#;
    const SLEPT: &str = r#"{"timestamp":"2026-01-02T03:30:00Z","type":"response_item","payload":{"type":"function_call_output","call_id":"fixture-sleep","output":"Wall time: 1800.0000 seconds\nSleep completed."}}"#;
    const RESUMED: &str = r#"{"timestamp":"2026-01-02T03:12:00Z","type":"response_item","payload":{"type":"function_call_output","call_id":"fixture-sleep","output":"Wall time: 720.0000 seconds\nSleep interrupted by new input."}}"#;
    const ABORTED_OUTPUT: &str = r#"{"timestamp":"2026-01-02T03:12:00Z","type":"response_item","payload":{"type":"function_call_output","call_id":"fixture-sleep","output":"aborted by user after 720.0s"}}"#;
    const REFUSED: &str = r#"{"type":"response_item","payload":{"type":"function_call_output","call_id":"fixture-sleep","output":"fixture refusal"}}"#;
    const ABORTED: &str = r#"{"timestamp":"2026-01-02T03:12:00Z","type":"event_msg","payload":{"type":"turn_aborted"}}"#;
    const COMPLETED: &str = r#"{"timestamp":"2026-01-02T03:12:00Z","type":"event_msg","payload":{"type":"task_complete"}}"#;
    const NEXT_MESSAGE: &str = r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":"A fictional request."}}}"#;
    const NEXT_EXEC: &str = r#"{"timestamp":"2026-01-02T04:00:00Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-next","name":"exec","input":"printf next"}}"#;
    const NEXT_EXEC_DONE: &str = r#"{"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"fixture-next","output":"next"}}"#;

    const SINCE: &str = "2026-01-02T03:00:00+00:00";
    const SLEEP_ARGUMENTS: &str = r#"{"duration_ms":1800000}"#;

    fn resting() -> RestPeriod {
        RestPeriod::Resting {
            since: SINCE.to_string(),
            until: "2026-01-02T03:30:00+00:00".to_string(),
        }
    }

    fn completed(ended_at: &str) -> RestPeriod {
        RestPeriod::Completed {
            since: SINCE.to_string(),
            ended_at: ended_at.to_string(),
        }
    }

    fn interrupted() -> RestPeriod {
        RestPeriod::Interrupted {
            since: SINCE.to_string(),
            ended_at: "2026-01-02T03:12:00+00:00".to_string(),
        }
    }

    fn cut_off() -> RestPeriod {
        RestPeriod::CutOff {
            since: SINCE.to_string(),
        }
    }

    fn operation(tool: &str, target: &str) -> ToolOperation {
        ToolOperation {
            tool: tool.to_string(),
            target: Some(target.to_string()),
            failed: false,
            failure: None,
        }
    }

    fn tool_use(tool: &str, target: &str) -> ToolGroupItem {
        ToolGroupItem::ToolUse {
            tool: tool.to_string(),
            target: Some(target.to_string()),
            failed: false,
            failure: None,
        }
    }

    fn rest_only(period: RestPeriod) -> ChatItem {
        ChatItem::ToolSummaryWithThinking {
            summary: String::new(),
            operations: Vec::new(),
            items: vec![ToolGroupItem::Rest(period)],
            timestamp: Some(SINCE.to_string()),
        }
    }

    fn exec_then_rest(period: RestPeriod) -> ChatItem {
        ChatItem::ToolSummaryWithThinking {
            summary: "exec ×1".to_string(),
            operations: vec![operation("exec", "printf sample")],
            items: vec![
                tool_use("exec", "printf sample"),
                ToolGroupItem::Rest(period),
            ],
            timestamp: Some("2026-01-02T02:59:00+00:00".to_string()),
        }
    }

    fn sleeping() -> ChatItem {
        ChatItem::ToolInProgressResting {
            tool: "sleep".to_string(),
            target: Some(SLEEP_ARGUMENTS.to_string()),
            rest: Rest {
                since: SINCE.to_string(),
                until: "2026-01-02T03:30:00+00:00".to_string(),
            },
        }
    }

    fn next_message() -> ChatItem {
        ChatItem::User {
            id: Some("fixture-turn-two:0".to_string()),
            text: "A fictional request.".to_string(),
            rewind_id: Some("fixture-turn-two".to_string()),
            queued_prompt_id: None,
            timestamp: None,
            from: None,
        }
    }

    fn next_exec() -> ChatItem {
        ChatItem::ToolSummary {
            summary: "exec ×1".to_string(),
            operations: vec![operation("exec", "printf next")],
            timestamp: Some("2026-01-02T04:00:00+00:00".to_string()),
        }
    }

    #[rstest]
    #[case::resting_alone(
        &[TURN_ONE, SLEEP],
        vec![rest_only(resting()), sleeping()],
    )]
    #[case::resting_after_a_tool(
        &[TURN_ONE, EXEC, EXEC_DONE, SLEEP],
        vec![exec_then_rest(resting()), sleeping()],
    )]
    #[case::slept_to_the_end(
        &[TURN_ONE, EXEC, EXEC_DONE, SLEEP, SLEPT],
        vec![exec_then_rest(completed("2026-01-02T03:30:00+00:00"))],
    )]
    #[case::resumed_by_a_message(
        &[TURN_ONE, SLEEP, RESUMED],
        vec![rest_only(completed("2026-01-02T03:12:00+00:00"))],
    )]
    #[case::interrupted_with_an_output(
        &[TURN_ONE, EXEC, EXEC_DONE, SLEEP, ABORTED_OUTPUT, ABORTED],
        vec![exec_then_rest(interrupted())],
    )]
    #[case::interrupted_without_an_output(
        &[TURN_ONE, EXEC, EXEC_DONE, SLEEP, ABORTED],
        vec![exec_then_rest(interrupted())],
    )]
    #[case::turn_completed_without_an_output(
        &[TURN_ONE, SLEEP, COMPLETED],
        vec![rest_only(cut_off())],
    )]
    #[case::next_turn_after_the_process_died(
        &[TURN_ONE, EXEC, EXEC_DONE, SLEEP, TURN_TWO, NEXT_MESSAGE, NEXT_EXEC, NEXT_EXEC_DONE],
        vec![exec_then_rest(cut_off()), next_message(), next_exec()],
    )]
    #[case::next_turn_without_a_message(
        &[TURN_ONE, SLEEP, TURN_TWO, NEXT_EXEC, NEXT_EXEC_DONE],
        vec![rest_only(cut_off()), next_exec()],
    )]
    #[case::rested_twice(
        &[TURN_ONE, SLEEP, SLEPT, SLEEP, RESUMED],
        vec![ChatItem::ToolSummaryWithThinking {
            summary: String::new(),
            operations: Vec::new(),
            items: vec![
                ToolGroupItem::Rest(completed("2026-01-02T03:30:00+00:00")),
                ToolGroupItem::Rest(completed("2026-01-02T03:12:00+00:00")),
            ],
            timestamp: Some(SINCE.to_string()),
        }],
    )]
    #[case::refused_without_resting(
        &[TURN_ONE, SLEEP, REFUSED],
        vec![ChatItem::ToolSummary {
            summary: "sleep ×1".to_string(),
            operations: vec![ToolOperation {
                tool: "sleep".to_string(),
                target: Some(SLEEP_ARGUMENTS.to_string()),
                failed: false,
                failure: None,
            }],
            timestamp: Some(SINCE.to_string()),
        }],
    )]
    fn shows_each_rest_among_the_tool_calls(
        #[case] records: &[&str],
        #[case] expected: Vec<ChatItem>,
    ) {
        assert_eq!(
            parse(Cursor::new(records.join("\n")), None).unwrap(),
            expected
        );
    }

    #[test]
    fn keeps_a_failure_beside_a_rest_in_the_items_only() {
        const FAILED_EXEC: &str = r#"{"timestamp":"2026-01-02T02:59:01Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"fixture-exec","status":"failed"}}"#;
        const SHELL: &str = r#"{"timestamp":"2026-01-02T02:59:02Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-shell","name":"shell","input":"printf other"}}"#;
        const SHELL_DONE: &str = r#"{"timestamp":"2026-01-02T02:59:03Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"fixture-shell","output":"other"}}"#;
        let records = [TURN_ONE, EXEC, FAILED_EXEC, SHELL, SHELL_DONE, SLEEP, SLEPT];

        assert_eq!(
            parse(Cursor::new(records.join("\n")), None).unwrap(),
            vec![ChatItem::ToolSummaryWithThinking {
                summary: "exec ×1 · shell ×1 · 1 failed".to_string(),
                operations: vec![
                    ToolOperation {
                        failed: true,
                        ..operation("exec", "printf sample")
                    },
                    operation("shell", "printf other"),
                ],
                items: vec![
                    ToolGroupItem::ToolUse {
                        tool: "exec".to_string(),
                        target: Some("printf sample".to_string()),
                        failed: true,
                        failure: Some(ToolFailure::Failed {
                            title: "Failed".to_string(),
                            reason: None,
                            output: None,
                        }),
                    },
                    tool_use("shell", "printf other"),
                    ToolGroupItem::Rest(completed("2026-01-02T03:30:00+00:00")),
                ],
                timestamp: Some("2026-01-02T02:59:00+00:00".to_string()),
            }]
        );
    }

    #[rstest]
    #[case::resting(
        resting(),
        json!({"type": "rest", "state": "resting", "since": SINCE, "until": "2026-01-02T03:30:00+00:00"}),
    )]
    #[case::completed(
        completed("2026-01-02T03:30:00+00:00"),
        json!({"type": "rest", "state": "completed", "since": SINCE, "endedAt": "2026-01-02T03:30:00+00:00"}),
    )]
    #[case::interrupted(
        interrupted(),
        json!({"type": "rest", "state": "interrupted", "since": SINCE, "endedAt": "2026-01-02T03:12:00+00:00"}),
    )]
    #[case::cut_off(
        cut_off(),
        json!({"type": "rest", "state": "cut_off", "since": SINCE}),
    )]
    fn sends_each_rest_in_the_shape_the_page_reads(
        #[case] period: RestPeriod,
        #[case] expected: Value,
    ) {
        assert_eq!(
            serde_json::to_value(ToolGroupItem::Rest(period)).unwrap(),
            expected
        );
    }
}
