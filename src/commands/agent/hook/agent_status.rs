//! Expiry of the status declared with `a agent status set`.

use crate::commands::agent::types::{HookEvent, HookInput, Session};

/// Keeps the declared status through a stop and drops it once the main thread
/// goes back to work, or stops again after being told that its wait settled.
pub(super) fn update(
    session: &mut Session,
    event: HookEvent,
    input: &HookInput,
    is_notification_turn: bool,
) {
    let resumed_work = match event {
        HookEvent::Stop | HookEvent::StopFailure | HookEvent::Interrupt => {
            // The turn that answered the message can end without using a tool.
            if session
                .agent_status
                .as_ref()
                .is_some_and(|status| status.wait.as_ref().is_some_and(|wait| wait.notified))
                && input.agent_id.is_none()
            {
                session.agent_status = None;
            }
            session.agent_status_clear_pending = session.agent_status.is_some();
            return;
        }
        // A human prompt starts new work whether or not a Stop was recorded.
        HookEvent::UserPromptSubmit => !is_notification_turn,
        HookEvent::PreToolUse
        | HookEvent::PostToolUse
        | HookEvent::PermissionRequest
        | HookEvent::PermissionDenied => session.agent_status_clear_pending,
        // An idle session can be compacted, and a resumed one waits for input.
        HookEvent::SessionStart => {
            session.agent_status_clear_pending
                && !matches!(input.source.as_deref(), Some("resume" | "compact"))
        }
        HookEvent::PreCompact
        | HookEvent::PostModelSwitch
        | HookEvent::Notification
        | HookEvent::SessionEnd => false,
    };

    // The status belongs to the main thread, not to its subagents.
    if resumed_work && input.agent_id.is_none() {
        session.agent_status = None;
        session.agent_status_clear_pending = false;
    }
}
