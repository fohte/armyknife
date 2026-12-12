use anyhow::Result;

use super::{
    Delivery, codex_steer, deliver_with_timestamp, ensure_fresh_session, ensure_not_self_notify,
    notify_session, resolve_notification_target, send_to_claude, send_to_codex, session_needs_wake,
    store, wake,
};
use crate::commands::agent::types::{Engine, SessionStatus};

pub(crate) fn notify_with_receiver_pid(
    session_id: &str,
    message: &str,
    from: Option<&str>,
    from_engine_hint: Option<Engine>,
) -> Result<(Delivery, Option<u32>)> {
    let result = notify_with_receiver_pid_inner(session_id, message, from, from_engine_hint);
    if let Err(error) = &result {
        log_delivery_result(session_id, from, Err(error));
    }
    result
}

fn notify_with_receiver_pid_inner(
    session_id: &str,
    message: &str,
    from: Option<&str>,
    from_engine_hint: Option<Engine>,
) -> Result<(Delivery, Option<u32>)> {
    ensure_not_self_notify(session_id, from)?;
    let sessions_dir = store::sessions_dir()?;
    let mut current_session_id = store::resolve_current_session_id_from(&sessions_dir, session_id)?;
    loop {
        let (resolved_session_id, initial_session) =
            resolve_notification_target(&sessions_dir, &current_session_id)?;
        current_session_id = resolved_session_id;
        ensure_not_self_notify(&current_session_id, from)?;
        if initial_session.sweep_signaled {
            anyhow::bail!("Session '{current_session_id}' is being stopped; refusing to notify");
        }
        let woke_session = session_needs_wake(&initial_session);
        if woke_session {
            wake::wake(&current_session_id)?;
        }

        let session_wake_lock = store::lock_session_for_wake(&sessions_dir, &current_session_id)?;
        let (latest_session_id, session) =
            resolve_notification_target(&sessions_dir, &current_session_id)?;
        if latest_session_id != current_session_id {
            drop(session_wake_lock);
            current_session_id = latest_session_id;
            continue;
        }

        ensure_fresh_session(
            &current_session_id,
            &initial_session,
            woke_session,
            &session,
        )?;
        let mut receiver_pid = None;
        let delivery = notify_session(
            &current_session_id,
            message,
            from,
            from_engine_hint,
            &session,
            |_| Ok(None),
            |session, content| {
                deliver_with_timestamp(&sessions_dir, session, content, |session, content| {
                    match session.engine {
                        Engine::Claude => {
                            receiver_pid = Some(send_to_claude(&session.session_id, content)?);
                            Ok(Delivery::Sent)
                        }
                        Engine::Codex => send_to_codex(
                            &session.session_id,
                            content,
                            matches!(
                                session.status,
                                SessionStatus::Running | SessionStatus::WaitingInput
                            ),
                            codex_steer::send_message,
                        ),
                    }
                })
            },
        )?;
        log_delivery_result(&current_session_id, from, Ok(&delivery));
        return Ok((delivery, receiver_pid));
    }
}

fn log_delivery_result(
    session_id: &str,
    from: Option<&str>,
    result: std::result::Result<&Delivery, &anyhow::Error>,
) {
    match result {
        Ok(delivery) => tracing::info!(
            event = "agent.peer.notify.delivered",
            to_session = %session_id,
            from_session = from.map(tracing::field::display),
            delivery = ?delivery,
        ),
        Err(error) => tracing::warn!(
            event = "agent.peer.notify.failed",
            to_session = %session_id,
            from_session = from.map(tracing::field::display),
            error = %format!("{error:#}"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::testing::capture_json_events;
    use rstest::rstest;

    #[rstest]
    #[case::sent(Delivery::Sent, "Sent")]
    #[case::steered(Delivery::Steered, "Steered")]
    #[case::started(Delivery::Started, "Started")]
    fn logs_successful_peer_delivery(#[case] delivery: Delivery, #[case] expected_delivery: &str) {
        let (_, events) = capture_json_events(tracing::Level::INFO, || {
            log_delivery_result("recipient-session", Some("sender-session"), Ok(&delivery));
        });

        assert_eq!(
            events,
            vec![serde_json::json!({
                "event": "agent.peer.notify.delivered",
                "to_session": "recipient-session",
                "from_session": "sender-session",
                "delivery": expected_delivery,
            })],
        );
    }

    #[test]
    fn logs_failed_peer_delivery_without_sender() {
        let error = anyhow::anyhow!("session has ended");
        let (_, events) = capture_json_events(tracing::Level::WARN, || {
            log_delivery_result("recipient-session", None, Err(&error));
        });

        assert_eq!(
            events,
            vec![serde_json::json!({
                "event": "agent.peer.notify.failed",
                "to_session": "recipient-session",
                "error": "session has ended",
            })],
        );
    }

    #[test]
    fn notify_with_receiver_pid_logs_self_notification_failure() {
        let (result, events) = capture_json_events(tracing::Level::WARN, || {
            notify_with_receiver_pid("fixture-session", "hello", Some("fixture-session"), None)
        });

        assert_eq!(
            (
                result.map(|_| "ok").map_err(|error| error.to_string()),
                events,
            ),
            (
                Err("Cannot notify your own session 'fixture-session'".to_string()),
                vec![serde_json::json!({
                    "event": "agent.peer.notify.failed",
                    "to_session": "fixture-session",
                    "from_session": "fixture-session",
                    "error": "Cannot notify your own session 'fixture-session'",
                })],
            ),
        );
    }
}
