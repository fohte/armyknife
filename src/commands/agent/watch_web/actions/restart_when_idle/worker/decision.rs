//! Whether the idle worker acts now or waits.

use std::time::Duration;

use chrono::{DateTime, Utc};

use super::retry_scheduler::RetryContext;
use crate::commands::agent::types::{Engine, Session};
use crate::commands::agent::watch_web::session_restart;

const MAX_CODEX_RETRIES: u8 = 5;

pub(super) enum IdleDecision {
    Wait,
    RetryCodex(RetryContext),
    RetryClaude {
        delay: Duration,
        context: RetryContext,
    },
    WaitForStoreEvent {
        retry_count: u8,
    },
    Ready,
}

pub(super) fn decide_when_idle(
    session: &Session,
    codex_idle: bool,
    context: RetryContext,
    grace_since: DateTime<Utc>,
    now: DateTime<Utc>,
) -> IdleDecision {
    if !super::super::accepts_held_message_except_codex(session)
        && !super::super::is_idle_except_codex(session)
    {
        return IdleDecision::Wait;
    }
    if session.engine == Engine::Codex && !codex_idle {
        let retry_count = context.codex_retries;
        return match next_codex_retry_context(context) {
            Some(context) => IdleDecision::RetryCodex(context),
            None => IdleDecision::WaitForStoreEvent { retry_count },
        };
    }
    if let Some(delay) = claude_restart_grace_delay(session, context.clone(), grace_since, now)
        && !delay.is_zero()
    {
        return IdleDecision::RetryClaude {
            delay,
            context: RetryContext {
                codex_retries: context.codex_retries,
                claude_grace_elapsed_for: Some(session.updated_at),
            },
        };
    }
    IdleDecision::Ready
}

fn claude_restart_grace_delay(
    session: &Session,
    context: RetryContext,
    since: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Option<Duration> {
    if session.engine != Engine::Claude
        || !session_restart::may_be_starting_turn(session.status)
        || context.claude_grace_elapsed_for.as_ref() == Some(&session.updated_at)
    {
        return None;
    }
    session_restart::stopped_restart_grace_remaining(since, now)
}

fn next_codex_retry_context(context: RetryContext) -> Option<RetryContext> {
    let next_retry = context.codex_retries.saturating_add(1);
    (next_retry <= MAX_CODEX_RETRIES).then_some(RetryContext {
        codex_retries: next_retry,
        claude_grace_elapsed_for: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_idle_rechecks_stop_after_the_retry_limit() {
        let retry_count = (0..=MAX_CODEX_RETRIES + 1)
            .map(|codex_retries| {
                next_codex_retry_context(RetryContext {
                    codex_retries,
                    claude_grace_elapsed_for: None,
                })
                .map(|context| context.codex_retries)
            })
            .collect::<Vec<_>>();

        assert_eq!(
            retry_count,
            vec![Some(1), Some(2), Some(3), Some(4), Some(5), None, None]
        );
    }
}
