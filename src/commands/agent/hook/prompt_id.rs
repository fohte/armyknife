//! Tracking of the turn a session is in, by the `prompt_id` of its hooks.

use crate::commands::agent::types::{HookEvent, HookInput, Session};

/// Records the turn of a main-thread hook. Returns `false` for an `Interrupt`
/// of an earlier turn, which must leave the record untouched.
pub(super) fn record(session: &mut Session, event: HookEvent, input: &HookInput) -> bool {
    // The hooks of `Interrupt` and of the next prompt run side by side, so the
    // next turn may have been recorded already.
    if event == HookEvent::Interrupt
        && let (Some(current), Some(interrupted)) = (&session.prompt_id, &input.prompt_id)
        && current != interrupted
    {
        return false;
    }
    // Not only `UserPromptSubmit`: not every turn that can be interrupted fires it.
    if input.agent_id.is_none() && input.prompt_id.is_some() {
        session.prompt_id.clone_from(&input.prompt_id);
    }
    true
}
