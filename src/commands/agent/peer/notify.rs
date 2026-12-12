//! `a agent peer notify` -- send a message to another session without going
//! through any session's own `SendMessage` tool call.
//!
//! `a agent peer` and `a agent peer wake` both assume a Claude Code session is
//! driving them (the session resolves a name, then calls its own
//! `SendMessage` tool). Some notifications have no session in the loop --
//! e.g. reporting that a delegated PR merged from inside `a agent close`
//! itself. This command is that missing send path: a Claude Code target gets
//! `claude_messaging`'s direct socket write, while a Codex target is steered
//! through its app-server.

use std::path::Path;

use anyhow::Result;
use clap::Args;

use super::wake;
use crate::commands::agent::bg;
use crate::commands::agent::claude_messaging;
use crate::commands::agent::claude_registry;
use crate::commands::agent::codex_steer;
use crate::commands::agent::error::CcError;
use crate::commands::agent::peer_message::{PEER_MESSAGE_END_TAG, PEER_MESSAGE_START_TAG};
use crate::commands::agent::store;
use crate::commands::agent::types::{Engine, Session, SessionStatus};
use crate::infra::notification::{self, Notification};
use crate::shared::env_var::{EnvVars, OwnSessionIdSource};
use crate::shared::log::short_run_id;
use crate::shared::sanitize::strip_angle_brackets;

const MAX_SESSION_ID_SUGGESTIONS: usize = 3;
const MAX_SESSION_ID_EDIT_DISTANCE: usize = 2;
const MIN_SESSION_ID_PREFIX_LENGTH: usize = 8;

#[derive(Args, Clone, PartialEq, Eq)]
pub struct NotifyArgs {
    /// Session ID to notify -- the `session_id` from `a agent peer`
    #[arg(required_unless_present = "parent", conflicts_with = "parent")]
    pub session_id: Option<String>,

    /// Notify the session that delegated to this one
    #[arg(long)]
    pub parent: bool,

    /// Message text to deliver as a user message to the target session
    #[arg(short = 'm', long = "message")]
    pub message: String,
}

/// The delivery path used by [`notify`]. Codex reports `Steered` versus
/// `Started` from armyknife's tracked pre-delivery status because app-server
/// returns the same response for both outcomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivery {
    /// Written to the target's messaging socket.
    Sent,
    /// Delivered through app-server while armyknife tracked an active turn.
    Steered,
    /// Delivered through app-server while armyknife tracked an idle thread.
    Started,
}

pub fn run(args: &NotifyArgs) -> Result<()> {
    let span = tracing::info_span!("agent.peer.notify", run_id = %short_run_id());
    let _enter = span.enter();
    let output = run_with(
        args,
        super::resolve_parent_session,
        notify,
        bg::save_undelivered,
        alert_user,
        |from, to, message, failed| {
            store::insert_watch_web_peer_out_message(from, to, message, chrono::Utc::now(), failed)
        },
    )?;
    if let Some(output) = output {
        println!("{output}");
    }
    Ok(())
}

fn run_with(
    args: &NotifyArgs,
    resolve_parent: impl FnOnce() -> Result<Session>,
    deliver: impl FnOnce(&str, &str, Option<&str>, Option<Engine>) -> Result<Delivery>,
    save: impl FnOnce(&str, &str, Option<i64>) -> Result<()>,
    alert_user: impl FnOnce(&str, &str),
    record_delivery: impl FnOnce(&str, &str, &str, bool) -> Result<i64>,
) -> Result<Option<String>> {
    let session_id =
        resolve_target_session_id(args, || resolve_parent().map(|session| session.session_id))?;
    let (from, from_engine_hint) = match resolve_sender() {
        Some((id, engine_hint)) => (Some(id), engine_hint),
        None => (None, None),
    };
    let (error, peer_out_message_id) = match deliver(
        &session_id,
        &args.message,
        from.as_deref(),
        from_engine_hint,
    ) {
        Ok(delivery) => {
            if let Some(from) = from.as_deref()
                && let Err(error) = record_delivery(from, &session_id, &args.message, false)
            {
                tracing::warn!(
                    event = "agent.peer.notify.record_failed",
                    from_session = %from,
                    to_session = %session_id,
                    error = %error,
                );
            }
            return Ok(Some(delivery_output(&session_id, &delivery)));
        }
        Err(error) => {
            let peer_out_message_id = from.as_deref().and_then(|from| {
                match record_delivery(from, &session_id, &args.message, true) {
                    Ok(id) => Some(id),
                    Err(record_error) => {
                        tracing::warn!(
                            event = "agent.peer.notify.record_failed",
                            from_session = %from,
                            to_session = %session_id,
                            error = %record_error,
                        );
                        None
                    }
                }
            });
            if is_permanent_failure(&error) {
                return Err(error);
            }
            (error, peer_out_message_id)
        }
    };

    // Redelivery sends the saved text as is, so it must already name the sender.
    let content = build_content(
        &args.message,
        from.as_deref(),
        sender_engine(from.as_deref(), from_engine_hint),
    );
    if let Err(save_error) = save(&session_id, &content, peer_out_message_id) {
        let failure = format!(
            "Failed to deliver to session {session_id}: {error:#}. Saving the message for a retry also failed: {save_error:#}"
        );
        tracing::warn!(
            event = "agent.peer.notify.save_failed",
            session = %session_id,
            error = %failure,
        );
        alert_user(&session_id, &failure);
        anyhow::bail!(failure);
    }
    tracing::warn!(
        event = "agent.peer.notify.saved_for_retry",
        session = %session_id,
        error = %format!("{error:#}"),
    );
    Ok(Some(format!(
        "Failed to deliver to session {session_id}: {error:#}. Saved the message; `a agent sweep` retries it for 24 hours."
    )))
}

/// These failures stay the same on every retry, so the sender has to see them.
fn is_permanent_failure(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<CcError>(),
        Some(
            CcError::SelfNotify(_)
                | CcError::InvalidSessionId(_)
                | CcError::SessionNotFound(_)
                | CcError::SessionEnded(_)
                | CcError::NoMessagingSocket(_)
                | CcError::NoTmuxInfo(_)
        )
    )
}

fn alert_user(session_id: &str, failure: &str) {
    let notification = Notification::new("Peer message not delivered", failure);
    if let Err(error) = notification::send(&notification) {
        tracing::warn!(
            event = "agent.peer.notify.alert_failed",
            session = %session_id,
            error = %error,
        );
    }
}

fn resolve_target_session_id(
    args: &NotifyArgs,
    resolve_parent: impl FnOnce() -> Result<String>,
) -> Result<String> {
    match (&args.session_id, args.parent) {
        (Some(session_id), false) => Ok(session_id.clone()),
        (None, true) => resolve_parent(),
        _ => anyhow::bail!("Exactly one of <session_id> or --parent must be specified"),
    }
}

fn delivery_output(session_id: &str, delivery: &Delivery) -> String {
    match delivery {
        Delivery::Sent => format!("Delivered to session {session_id}."),
        Delivery::Steered => {
            format!("Injected into the running turn of Codex session {session_id}.")
        }
        Delivery::Started => {
            format!("Started a new turn in idle Codex session {session_id}.")
        }
    }
}

/// Resolves this process's own session_id for the `<peer-message>` sender
/// line, trying `ARMYKNIFE_SESSION_ID` (set by the Claude Code `session-start`
/// hook) before each engine's own ambient session env var -- present for a
/// plain `claude`/`codex` CLI invocation, including one whose hooks aren't
/// registered.
/// Returns `None` when nothing resolves (e.g. `a agent close` has no session
/// in the loop), which sends the message unwrapped.
///
/// The paired `Engine` is only a fallback guess, used by [`notify`] when the
/// resolved ID isn't in armyknife's store: `ARMYKNIFE_SESSION_ID` carries no
/// engine hint of its own, so only the engine-specific variables pair with a
/// guess.
///
/// Only called from [`run`], not [`notify`] itself: reading these env vars
/// inside `notify` would make `merge_notify`'s direct calls pick up
/// whichever session's env happens to be ambient in the calling process,
/// misattributing an automated merge notification as a personal message.
fn resolve_sender() -> Option<(String, Option<Engine>)> {
    let env = EnvVars::load();
    let (id, source) = env.own_session_id_with_source()?;
    // The armyknife hook ID has no engine hint. Provider IDs retain the
    // engine-specific fallback used when the session is not in the store.
    let engine_hint = match source {
        OwnSessionIdSource::Armyknife => None,
        OwnSessionIdSource::ClaudeCode => Some(Engine::Claude),
        OwnSessionIdSource::Codex => Some(Engine::Codex),
    };
    Some((id, engine_hint))
}

fn ensure_not_self_notify(session_id: &str, from: Option<&str>) -> Result<()> {
    if from == Some(session_id) {
        return Err(CcError::SelfNotify(session_id.to_string()).into());
    }
    Ok(())
}

fn session_not_found_error(session_id: &str) -> anyhow::Error {
    let suggestions = match store::list_sessions() {
        Ok(sessions) => similar_session_ids(session_id, &sessions),
        // Suggestions are best effort; keep the original lookup error if listing fails.
        Err(_) => Vec::new(),
    };

    if suggestions.is_empty() {
        return CcError::SessionNotFound(session_id.to_string()).into();
    }

    let suggestions = suggestions
        .iter()
        .map(|suggestion| format!("- {suggestion}"))
        .collect::<Vec<_>>()
        .join("\n");
    CcError::SessionNotFound(indoc::formatdoc! {"
        {session_id}
        Did you mean:
        {suggestions}"
    })
    .into()
}

#[derive(Debug)]
struct SessionIdSuggestion {
    session_id: String,
    edit_distance: usize,
    common_prefix_length: usize,
}

fn similar_session_ids(session_id: &str, sessions: &[Session]) -> Vec<String> {
    let mut suggestions: Vec<_> = sessions
        .iter()
        .filter(|session| session.status != SessionStatus::Ended)
        .filter(|session| session.session_id != session_id)
        .filter_map(|session| {
            let edit_distance = levenshtein_distance(session_id, &session.session_id);
            let common_prefix_length = common_prefix_length(session_id, &session.session_id);
            (edit_distance <= MAX_SESSION_ID_EDIT_DISTANCE
                || common_prefix_length >= MIN_SESSION_ID_PREFIX_LENGTH)
                .then(|| SessionIdSuggestion {
                    session_id: session.session_id.clone(),
                    edit_distance,
                    common_prefix_length,
                })
        })
        .collect();

    let best_prefix_length = suggestions
        .iter()
        .filter(|suggestion| suggestion.edit_distance > MAX_SESSION_ID_EDIT_DISTANCE)
        .map(|suggestion| suggestion.common_prefix_length)
        .max();
    let unique_best_prefix_id = best_prefix_length.and_then(|best_prefix_length| {
        let mut best_matches = suggestions.iter().filter(|suggestion| {
            suggestion.edit_distance > MAX_SESSION_ID_EDIT_DISTANCE
                && suggestion.common_prefix_length == best_prefix_length
        });
        let best_match = best_matches.next()?;
        best_matches
            .next()
            .is_none()
            .then(|| best_match.session_id.clone())
    });
    suggestions.retain(|suggestion| {
        suggestion.edit_distance <= MAX_SESSION_ID_EDIT_DISTANCE
            || unique_best_prefix_id.as_ref() == Some(&suggestion.session_id)
    });

    suggestions.sort_by(|left, right| {
        let key = |suggestion: &SessionIdSuggestion| {
            let is_edit_match = suggestion.edit_distance <= MAX_SESSION_ID_EDIT_DISTANCE;
            (
                !is_edit_match,
                if is_edit_match {
                    suggestion.edit_distance
                } else {
                    0
                },
                std::cmp::Reverse(suggestion.common_prefix_length),
                suggestion.edit_distance,
            )
        };

        key(left)
            .cmp(&key(right))
            .then_with(|| left.session_id.cmp(&right.session_id))
    });
    suggestions.truncate(MAX_SESSION_ID_SUGGESTIONS);
    suggestions
        .into_iter()
        .map(|suggestion| suggestion.session_id)
        .collect()
}

fn common_prefix_length(left: &str, right: &str) -> usize {
    left.chars()
        .zip(right.chars())
        .take_while(|(left, right)| left == right)
        .count()
}

fn levenshtein_distance(left: &str, right: &str) -> usize {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut current = vec![0; right.len() + 1];

    for (left_index, left_char) in left.iter().enumerate() {
        current[0] = left_index + 1;
        for (right_index, right_char) in right.iter().enumerate() {
            let substitution_cost = if left_char == right_char { 0 } else { 1 };
            current[right_index + 1] = (previous[right_index + 1] + 1)
                .min(current[right_index] + 1)
                .min(previous[right_index] + substitution_cost);
        }
        std::mem::swap(&mut previous, &mut current);
    }

    previous[right.len()]
}

pub fn notify(
    session_id: &str,
    message: &str,
    from: Option<&str>,
    from_engine_hint: Option<Engine>,
) -> Result<Delivery> {
    notify_with_receiver_pid(session_id, message, from, from_engine_hint)
        .map(|(delivery, _)| delivery)
}

pub(crate) fn notify_with_receiver_pid(
    session_id: &str,
    message: &str,
    from: Option<&str>,
    from_engine_hint: Option<Engine>,
) -> Result<(Delivery, Option<u32>)> {
    let mut target_session_id = session_id.to_string();
    let result = notify_with_receiver_pid_inner(
        session_id,
        message,
        from,
        from_engine_hint,
        &mut target_session_id,
    );
    log_delivery_result(&target_session_id, from, &result);
    result
}

fn notify_with_receiver_pid_inner(
    session_id: &str,
    message: &str,
    from: Option<&str>,
    from_engine_hint: Option<Engine>,
    target_session_id: &mut String,
) -> Result<(Delivery, Option<u32>)> {
    ensure_not_self_notify(session_id, from)?;
    let sessions_dir = store::sessions_dir()?;
    let mut current_session_id = store::resolve_current_session_id_from(&sessions_dir, session_id)?;
    *target_session_id = current_session_id.clone();
    loop {
        let (resolved_session_id, initial_session) =
            resolve_notification_target(&sessions_dir, &current_session_id)?;
        current_session_id = resolved_session_id;
        *target_session_id = current_session_id.clone();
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
        *target_session_id = latest_session_id.clone();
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
        return Ok((delivery, receiver_pid));
    }
}

fn log_delivery_result(
    session_id: &str,
    from: Option<&str>,
    result: &Result<(Delivery, Option<u32>)>,
) {
    match (result, from) {
        (Ok((delivery, _)), Some(from)) => tracing::info!(
            event = "agent.peer.notify.delivered",
            to_session = %session_id,
            from_session = %from,
            delivery = ?delivery,
        ),
        (Ok((delivery, _)), None) => tracing::info!(
            event = "agent.peer.notify.delivered",
            to_session = %session_id,
            delivery = ?delivery,
        ),
        (Err(error), Some(from)) => tracing::warn!(
            event = "agent.peer.notify.failed",
            to_session = %session_id,
            from_session = %from,
            error = %format!("{error:#}"),
        ),
        (Err(error), None) => tracing::warn!(
            event = "agent.peer.notify.failed",
            to_session = %session_id,
            error = %format!("{error:#}"),
        ),
    }
}

fn resolve_notification_target(sessions_dir: &Path, session_id: &str) -> Result<(String, Session)> {
    let current_session_id = store::resolve_current_session_id_from(sessions_dir, session_id)?;
    let session = store::load_session_from(sessions_dir, &current_session_id)?
        .ok_or_else(|| session_not_found_error(&current_session_id))?;
    Ok((current_session_id, session))
}

fn session_needs_wake(session: &Session) -> bool {
    session.status == SessionStatus::Paused
        || (session.archived_at.is_some() && session.status != SessionStatus::Ended)
}

fn ensure_fresh_session(
    session_id: &str,
    initial_session: &Session,
    woke_session: bool,
    session: &Session,
) -> Result<()> {
    if session.sweep_signaled {
        anyhow::bail!("Session '{session_id}' is being stopped; refusing to notify");
    }
    if session.status == SessionStatus::Paused
        && (!woke_session || session.updated_at != initial_session.updated_at)
    {
        anyhow::bail!("Session '{session_id}' changed while waiting to notify; refusing to notify");
    }

    Ok(())
}

fn notify_session(
    session_id: &str,
    message: &str,
    from: Option<&str>,
    from_engine_hint: Option<Engine>,
    session: &Session,
    wake_session: impl FnOnce(&str) -> Result<Option<String>>,
    deliver: impl FnOnce(&Session, &str) -> Result<Delivery>,
) -> Result<Delivery> {
    if session.sweep_signaled {
        anyhow::bail!("Session '{session_id}' is being stopped; refusing to notify");
    }
    match notify_readiness(session.status) {
        NotifyReadiness::Refused => {
            return Err(CcError::SessionEnded(session_id.to_string()).into());
        }
        NotifyReadiness::NeedsWake => {
            wake_session(session_id)?;
        }
        NotifyReadiness::Ready => {}
    }

    let content = build_content(message, from, sender_engine(from, from_engine_hint));
    deliver(session, &content)
}

fn deliver_with_timestamp(
    sessions_dir: &Path,
    session: &Session,
    content: &str,
    deliver: impl FnOnce(&Session, &str) -> Result<Delivery>,
) -> Result<Delivery> {
    let delivery = deliver(session, content)?;
    if let Err(error) = mark_session_updated_for_delivery(sessions_dir, &session.session_id) {
        tracing::warn!(
            event = "agent.peer.notify.timestamp_update_failed",
            session = %session.session_id,
            error = %error,
            "delivered peer message without updating the session timestamp"
        );
    }
    Ok(delivery)
}

fn mark_session_updated_for_delivery(sessions_dir: &Path, session_id: &str) -> Result<()> {
    store::update_session_in(sessions_dir, session_id, |session| {
        session.updated_at = chrono::Utc::now();
        true
    })
}

fn send_to_codex<S>(session_id: &str, content: &str, was_active: bool, steer: S) -> Result<Delivery>
where
    S: FnOnce(&str, &str) -> codex_steer::Result<()>,
{
    match steer(session_id, content) {
        Ok(()) if was_active => Ok(Delivery::Steered),
        Ok(()) => Ok(Delivery::Started),
        Err(error) => Err(error.into()),
    }
}

fn send_to_claude(session_id: &str, content: &str) -> Result<u32> {
    let connection = claude_registry::load_peer_connection(session_id).ok_or_else(|| {
        anyhow::anyhow!("no active Claude Code session registry entry for session {session_id}")
    })?;
    let socket_path = connection
        .messaging_socket_path
        .ok_or_else(|| CcError::NoMessagingSocket(session_id.to_string()))?;
    claude_messaging::send_message(&socket_path, connection.pid, content)?;
    Ok(connection.pid)
}

/// Best-effort: `from` not resolving to a tracked session (unknown ID, lookup
/// error) just means the engine falls back to `hint` (or is omitted), not a
/// reason to fail the whole notification.
fn sender_engine(from: Option<&str>, hint: Option<Engine>) -> Option<Engine> {
    from.and_then(|f| store::load_session(f).ok().flatten().map(|s| s.engine))
        .or(hint)
}

/// Wraps `message` in a `<peer-message>` envelope naming `from` (and its
/// engine, when resolved) when given, otherwise passes `message` through
/// unchanged (existing callers, e.g. `merge_notify`, already wrap their own
/// message in their own envelope). `from` goes through `strip_angle_brackets`
/// since it's caller-supplied and could otherwise close the envelope early.
fn build_content(message: &str, from: Option<&str>, from_engine: Option<Engine>) -> String {
    match from {
        None => message.to_string(),
        Some(from) => {
            let from = strip_angle_brackets(from);
            let engine_line = from_engine
                .map(|e| format!("\n- Sender engine: {}", e.process_name()))
                .unwrap_or_default();
            indoc::formatdoc! {"
                {PEER_MESSAGE_START_TAG}
                - From session_id: {from}{engine_line}

                {message}
                {PEER_MESSAGE_END_TAG}"}
        }
    }
}

/// Whether `notify` can send immediately, must resume the session first, or
/// must refuse outright, based on armyknife's own tracked session status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NotifyReadiness {
    Ready,
    NeedsWake,
    /// `Ended` means the user intentionally terminated the session --
    /// armyknife must not resurrect it just to deliver a notification.
    Refused,
}

fn notify_readiness(status: SessionStatus) -> NotifyReadiness {
    match status {
        SessionStatus::Ended => NotifyReadiness::Refused,
        SessionStatus::Paused => NotifyReadiness::NeedsWake,
        SessionStatus::Running
        | SessionStatus::WaitingInput
        | SessionStatus::Stopped
        | SessionStatus::Failed => NotifyReadiness::Ready,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::types::TmuxInfo;
    use crate::shared::testing::capture_json_events;
    use chrono::Utc;
    use rstest::{fixture, rstest};
    use std::cell::RefCell;
    use std::path::PathBuf;

    struct TestSessionStore {
        _temp_dir: tempfile::TempDir,
        cache_home: String,
        sessions_dir: PathBuf,
    }

    #[fixture]
    fn session_store() -> TestSessionStore {
        let temp_dir = tempfile::tempdir().expect("temporary session store should be created");
        let cache_home = temp_dir.path().to_string_lossy().into_owned();
        let sessions_dir = temp_dir.path().join("armyknife/cc/sessions");
        TestSessionStore {
            _temp_dir: temp_dir,
            cache_home,
            sessions_dir,
        }
    }

    fn suggestion_session(session_id: &str, status: SessionStatus, engine: Engine) -> Session {
        Session {
            launch_id: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: session_id.to_string(),
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/tmp/test-session"),
            transcript_path: None,
            tty: None,
            tmux_info: None::<TmuxInfo>,
            status,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: Default::default(),
            pending_agent_task_ids: Default::default(),
            pending_permission_agent_ids: Default::default(),
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            agent_status: None,
            agent_status_clear_pending: false,
            archived_at: None,
            engine,
            model: None,
            effort: None,
        }
    }

    #[rstest]
    #[case::sent(Delivery::Sent, "Sent")]
    #[case::steered(Delivery::Steered, "Steered")]
    #[case::started(Delivery::Started, "Started")]
    fn logs_successful_peer_delivery(#[case] delivery: Delivery, #[case] expected_delivery: &str) {
        let result = Ok((delivery, None));
        let (_, events) = capture_json_events(tracing::Level::INFO, || {
            log_delivery_result("recipient-session", Some("sender-session"), &result);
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
        let result = Err(anyhow::anyhow!("session has ended"));
        let (_, events) = capture_json_events(tracing::Level::WARN, || {
            log_delivery_result("recipient-session", None, &result);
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

    #[rstest]
    #[case::success(Ok(Delivery::Sent), Ok(Delivery::Sent), true, true)]
    #[case::failure(
        Err("delivery failed"),
        Err("delivery failed".to_string()),
        false,
        false
    )]
    fn peer_delivery_updates_the_stopped_session_timestamp_after_success(
        session_store: TestSessionStore,
        #[case] delivery: std::result::Result<Delivery, &'static str>,
        #[case] expected_delivery: std::result::Result<Delivery, String>,
        #[case] expected_timestamp_updated: bool,
        #[case] expected_grace_active: bool,
    ) {
        let mut session =
            suggestion_session("fixture-session", SessionStatus::Stopped, Engine::Claude);
        session.updated_at = Utc::now() - chrono::Duration::seconds(11);
        let stopped_at = session.updated_at;
        store::save_session_to(&session_store.sessions_dir, &session).unwrap();

        let _wake_lock =
            store::lock_session_for_wake(&session_store.sessions_dir, &session.session_id).unwrap();
        let actual_delivery = notify_session(
            &session.session_id,
            "hello",
            None,
            None,
            &session,
            |_| Ok(None),
            |session, content| {
                deliver_with_timestamp(&session_store.sessions_dir, session, content, |_, _| {
                    match delivery {
                        Ok(delivery) => Ok(delivery),
                        Err(error) => Err(anyhow::anyhow!(error)),
                    }
                })
            },
        )
        .map_err(|error| error.to_string());
        let delivered_at =
            store::load_session_from(&session_store.sessions_dir, &session.session_id)
                .unwrap()
                .unwrap()
                .updated_at;

        assert_eq!(
            (
                actual_delivery,
                delivered_at > stopped_at,
                Utc::now() - delivered_at < chrono::Duration::seconds(10),
            ),
            (
                expected_delivery,
                expected_timestamp_updated,
                expected_grace_active,
            ),
        );
    }

    fn missing_session_error(
        session_store: &TestSessionStore,
        session_id: &str,
        sessions: &[(&str, SessionStatus, Engine)],
    ) -> (String, bool) {
        for (id, status, engine) in sessions {
            store::save_session_to(
                &session_store.sessions_dir,
                &suggestion_session(id, *status, *engine),
            )
            .expect("test session should be stored");
        }

        temp_env::with_vars(
            [("XDG_CACHE_HOME", Some(session_store.cache_home.as_str()))],
            || {
                let error = notify(session_id, "hello", None, None)
                    .expect_err("untracked session should be rejected");
                (error.to_string(), is_permanent_failure(&error))
            },
        )
    }

    fn session(session_id: &str, cwd: &str, ancestor_session_ids: Vec<String>) -> Session {
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: session_id.to_string(),
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from(cwd),
            transcript_path: None,
            tty: None,
            tmux_info: None::<TmuxInfo>,
            status: SessionStatus::Running,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            ancestor_session_ids,
            pending_bg_task_ids: Default::default(),
            pending_agent_task_ids: Default::default(),
            pending_permission_agent_ids: Default::default(),
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            agent_status: None,
            agent_status_clear_pending: false,
            engine: Engine::Claude,
            model: None,
            effort: None,
        }
    }

    #[rstest]
    #[case::same_session(
        "session-a",
        Some("session-a"),
        Err("Cannot notify your own session 'session-a'".to_string())
    )]
    #[case::different_session("session-a", Some("session-b"), Ok(()))]
    #[case::sender_unknown("session-a", None, Ok(()))]
    fn self_notification_guard_cases(
        #[case] session_id: &str,
        #[case] from: Option<&str>,
        #[case] expected: std::result::Result<(), String>,
    ) {
        assert_eq!(
            ensure_not_self_notify(session_id, from).map_err(|error| error.to_string()),
            expected,
        );
    }

    #[test]
    fn run_rejects_notification_to_resolved_sender() {
        let result = temp_env::with_vars(
            [
                ("ARMYKNIFE_SESSION_ID", Some("session-a")),
                ("CLAUDE_CODE_SESSION_ID", None::<&str>),
                ("CODEX_SESSION_ID", None::<&str>),
            ],
            || {
                run(&NotifyArgs {
                    session_id: Some("session-a".to_string()),
                    parent: false,
                    message: "hello".to_string(),
                })
            },
        );

        assert_eq!(
            result.map_err(|error| error.to_string()),
            Err("Cannot notify your own session 'session-a'".to_string()),
        );
    }

    #[test]
    fn recording_failure_does_not_change_a_successful_delivery() {
        let cache_dir = tempfile::tempdir().expect("cache directory should be created");
        let cache_home = cache_dir.path().to_string_lossy().to_string();
        let args = NotifyArgs {
            session_id: Some("fixture-target".to_string()),
            parent: false,
            message: "Expanded fictional request body".to_string(),
        };
        let mut records = Vec::new();
        let mut saved = Vec::new();
        let mut alerts = Vec::new();

        let result = temp_env::with_vars(
            [
                ("XDG_CACHE_HOME", Some(cache_home.as_str())),
                ("ARMYKNIFE_SESSION_ID", Some("fixture-sender")),
                ("CLAUDE_CODE_SESSION_ID", None::<&str>),
                ("CODEX_SESSION_ID", None::<&str>),
            ],
            || {
                run_with(
                    &args,
                    || anyhow::bail!("the target is explicit"),
                    |_, _, _, _| Ok(Delivery::Sent),
                    |target, content, peer_out_message_id| {
                        saved.push((target.to_string(), content.to_string(), peer_out_message_id));
                        Ok(())
                    },
                    |target, failure| alerts.push((target.to_string(), failure.to_string())),
                    |from, to, message, failed| {
                        records.push((
                            from.to_string(),
                            to.to_string(),
                            message.to_string(),
                            failed,
                        ));
                        anyhow::bail!("fixture database error")
                    },
                )
            },
        );

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                records,
                saved,
                alerts,
            ),
            (
                Ok(Some("Delivered to session fixture-target.".to_string())),
                vec![(
                    "fixture-sender".to_string(),
                    "fixture-target".to_string(),
                    "Expanded fictional request body".to_string(),
                    false,
                )],
                Vec::new(),
                Vec::new(),
            ),
        );
    }

    #[test]
    fn parent_target_is_delivered_to_the_notifier() {
        use clap::Parser;

        let cache_dir = tempfile::tempdir().expect("cache directory should be created");
        let cache_home = cache_dir.path().to_string_lossy().to_string();
        let sessions_dir = cache_dir.path().join("armyknife/cc/sessions");
        let child = session(
            "child-session",
            cache_dir
                .path()
                .to_str()
                .expect("temporary path should be UTF-8"),
            vec!["root-session".to_string(), "parent-session".to_string()],
        );
        let parent = session(
            "parent-session",
            cache_dir
                .path()
                .to_str()
                .expect("temporary path should be UTF-8"),
            vec![],
        );
        store::save_session_to(&sessions_dir, &child).expect("child session should be saved");
        store::save_session_to(&sessions_dir, &parent).expect("parent session should be saved");

        let cli = crate::cli::Cli::try_parse_from([
            "a", "agent", "peer", "notify", "--parent", "-m", "hello",
        ])
        .expect("parent notification arguments should parse");
        let crate::cli::Commands::Agent(crate::commands::agent::AgentCommands::Peer(
            super::super::PeerCommands::Notify(args),
        )) = cli.command
        else {
            panic!("CLI should parse a peer notify command");
        };
        let mut deliveries = Vec::new();
        let sent_at = chrono::DateTime::parse_from_rfc3339("2026-06-01T12:30:00Z")
            .expect("fixture timestamp should parse")
            .with_timezone(&chrono::Utc);

        let result = temp_env::with_vars(
            [
                ("XDG_CACHE_HOME", Some(cache_home.as_str())),
                ("ARMYKNIFE_SESSION_ID", Some("child-session")),
                ("CODEX_SESSION_ID", None::<&str>),
                ("CLAUDE_CODE_SESSION_ID", None::<&str>),
            ],
            || {
                run_with(
                    &args,
                    super::super::resolve_parent_session,
                    |target, message, from, engine| {
                        deliveries.push((
                            target.to_string(),
                            message.to_string(),
                            from.map(str::to_string),
                            engine,
                        ));
                        Ok(Delivery::Sent)
                    },
                    |_, _, _| Ok(()),
                    |_, _| {},
                    |from, to, message, failed| {
                        store::insert_watch_web_peer_out_message(from, to, message, sent_at, failed)
                    },
                )
            },
        );
        let records = store::WatchWebReadStore::open(&sessions_dir)
            .watch_web_peer_out_messages("child-session")
            .expect("delivered peer message should be saved");

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                deliveries,
                records,
            ),
            (
                Ok(Some("Delivered to session parent-session.".to_string())),
                vec![(
                    "parent-session".to_string(),
                    "hello".to_string(),
                    Some("child-session".to_string()),
                    None,
                )],
                vec![store::WatchWebPeerOutMessage {
                    id: 1,
                    from_session_id: "child-session".to_string(),
                    to_session_id: "parent-session".to_string(),
                    content: "hello".to_string(),
                    sent_at,
                    failed: false,
                }],
            ),
        );
    }

    const ENVELOPED_HELLO: &str = indoc::indoc! {"
        <peer-message>
        - From session_id: fixture-sender
        - Sender engine: codex

        hello
        </peer-message>"};

    type DeliveryFailureOutcome = (
        std::result::Result<Option<String>, String>,
        Vec<(String, String, Option<i64>)>,
        Vec<(String, String)>,
        Vec<(String, String, String, bool)>,
    );

    fn run_with_delivery_result(
        delivery: Result<Delivery>,
        save_result: Result<()>,
    ) -> DeliveryFailureOutcome {
        let cache_dir = tempfile::tempdir().expect("cache directory should be created");
        let cache_home = cache_dir.path().to_string_lossy().to_string();
        let args = NotifyArgs {
            session_id: Some("fixture-target".to_string()),
            parent: false,
            message: "hello".to_string(),
        };
        let mut saved = Vec::new();
        let mut alerts = Vec::new();
        let mut records = Vec::new();

        let result = temp_env::with_vars(
            [
                ("XDG_CACHE_HOME", Some(cache_home.as_str())),
                ("ARMYKNIFE_SESSION_ID", None::<&str>),
                ("CLAUDE_CODE_SESSION_ID", None::<&str>),
                ("CODEX_SESSION_ID", Some("fixture-sender")),
            ],
            || {
                run_with(
                    &args,
                    || anyhow::bail!("the target is explicit"),
                    |_, _, _, _| delivery,
                    |target, content, peer_out_message_id| {
                        saved.push((target.to_string(), content.to_string(), peer_out_message_id));
                        save_result
                    },
                    |target, failure| alerts.push((target.to_string(), failure.to_string())),
                    |from, to, message, failed| {
                        records.push((
                            from.to_string(),
                            to.to_string(),
                            message.to_string(),
                            failed,
                        ));
                        Ok(42)
                    },
                )
            },
        );

        (
            result.map_err(|error| error.to_string()),
            saved,
            alerts,
            records,
        )
    }

    #[test]
    fn retryable_failure_saves_the_enveloped_message_and_succeeds() {
        let actual = run_with_delivery_result(Err(anyhow::anyhow!("fixture failure")), Ok(()));

        assert_eq!(
            actual,
            (
                Ok(Some(
                    "Failed to deliver to session fixture-target: fixture failure. Saved the message; `a agent sweep` retries it for 24 hours."
                        .to_string()
                )),
                vec![(
                    "fixture-target".to_string(),
                    ENVELOPED_HELLO.to_string(),
                    Some(42),
                )],
                Vec::new(),
                vec![("fixture-sender".to_string(), "fixture-target".to_string(), "hello".to_string(), true)],
            ),
        );
    }

    #[test]
    fn save_failure_reports_both_causes_and_alerts_the_user() {
        let actual = run_with_delivery_result(
            Err(anyhow::anyhow!("fixture failure")),
            Err(anyhow::anyhow!("fixture disk full")),
        );

        let failure = "Failed to deliver to session fixture-target: fixture failure. Saving the message for a retry also failed: fixture disk full".to_string();
        assert_eq!(
            actual,
            (
                Err(failure.clone()),
                vec![(
                    "fixture-target".to_string(),
                    ENVELOPED_HELLO.to_string(),
                    Some(42),
                )],
                vec![("fixture-target".to_string(), failure)],
                vec![(
                    "fixture-sender".to_string(),
                    "fixture-target".to_string(),
                    "hello".to_string(),
                    true
                )],
            ),
        );
    }

    #[rstest]
    #[case::self_notify(CcError::SelfNotify("fixture".to_string()))]
    #[case::invalid_id(CcError::InvalidSessionId("fixture".to_string()))]
    #[case::not_found(CcError::SessionNotFound("fixture".to_string()))]
    #[case::ended(CcError::SessionEnded("fixture".to_string()))]
    #[case::no_socket(CcError::NoMessagingSocket("fixture".to_string()))]
    #[case::no_tmux(CcError::NoTmuxInfo("fixture".to_string()))]
    fn permanent_failure_stays_an_error_without_saving(#[case] error: CcError) {
        let expected = error.to_string();

        let actual = run_with_delivery_result(Err(error.into()), Ok(()));

        assert_eq!(
            actual,
            (
                Err(expected),
                Vec::new(),
                Vec::new(),
                vec![(
                    "fixture-sender".to_string(),
                    "fixture-target".to_string(),
                    "hello".to_string(),
                    true
                )],
            ),
        );
    }

    #[test]
    fn successful_delivery_saves_nothing() {
        let actual = run_with_delivery_result(Ok(Delivery::Sent), Ok(()));

        assert_eq!(
            actual,
            (
                Ok(Some("Delivered to session fixture-target.".to_string())),
                Vec::new(),
                Vec::new(),
                vec![(
                    "fixture-sender".to_string(),
                    "fixture-target".to_string(),
                    "hello".to_string(),
                    false
                )],
            ),
        );
    }

    #[rstest]
    #[case::explicit_session_id(
        vec!["a", "agent", "peer", "notify", "parent-session", "-m", "hello"],
        true
    )]
    #[case::parent_flag(
        vec!["a", "agent", "peer", "notify", "--parent", "-m", "hello"],
        true
    )]
    #[case::missing_target(vec!["a", "agent", "peer", "notify", "-m", "hello"], false)]
    #[case::both_targets(
        vec![
            "a",
            "agent",
            "peer",
            "notify",
            "parent-session",
            "--parent",
            "-m",
            "hello"
        ],
        false
    )]
    fn notify_target_arguments_cases(#[case] argv: Vec<&str>, #[case] accepted: bool) {
        use clap::Parser;

        assert_eq!(crate::cli::Cli::try_parse_from(argv).is_ok(), accepted);
    }

    #[rstest]
    #[case::explicit_session_id(Some("target-session"), false, Ok("target-session"))]
    #[case::parent(None, true, Ok("parent-session"))]
    #[case::missing_target(
        None,
        false,
        Err("Exactly one of <session_id> or --parent must be specified")
    )]
    #[case::conflicting_targets(
        Some("target-session"),
        true,
        Err("Exactly one of <session_id> or --parent must be specified")
    )]
    fn resolve_target_session_id_cases(
        #[case] session_id: Option<&str>,
        #[case] parent: bool,
        #[case] expected: std::result::Result<&str, &str>,
    ) {
        let args = NotifyArgs {
            session_id: session_id.map(str::to_string),
            parent,
            message: "hello".to_string(),
        };

        let actual = resolve_target_session_id(&args, || Ok("parent-session".to_string()))
            .map_err(|error| error.to_string());

        assert_eq!(actual, expected.map(str::to_string).map_err(str::to_string));
    }

    #[rstest]
    #[case::single_character_substitution(
        "1b2c3d4-e5f6-4a7b-8c9d-0e1f2a3b4c5d",
        &[("1b2c3d4-e5f6-4a7b-8c9d-0e1f2a3b4c5e", SessionStatus::Running, Engine::Claude)],
        indoc::indoc! {"
            Session not found: 1b2c3d4-e5f6-4a7b-8c9d-0e1f2a3b4c5d
            Did you mean:
            - 1b2c3d4-e5f6-4a7b-8c9d-0e1f2a3b4c5e
        "}.trim_end()
    )]
    #[case::matching_first_uuid_block(
        "5a6b7c8d-1029-4c8d-a1b2-c3d4e5f60718",
        &[("5a6b7c8d-e9f0-4a1b-8c2d-3e4f5a6b7c8d", SessionStatus::Stopped, Engine::Codex)],
        indoc::indoc! {"
            Session not found: 5a6b7c8d-1029-4c8d-a1b2-c3d4e5f60718
            Did you mean:
            - 5a6b7c8d-e9f0-4a1b-8c2d-3e4f5a6b7c8d
        "}.trim_end()
    )]
    #[case::insufficient_prefix_is_ignored(
        "4f2a1111-1111-4111-8111-111111111111",
        &[("4f2b2222-2222-4222-8222-222222222222", SessionStatus::Running, Engine::Codex)],
        "Session not found: 4f2a1111-1111-4111-8111-111111111111"
    )]
    #[case::no_close_candidate(
        "8f7e6d5c-4b3a-2910-a1b2-c3d4e5f60718",
        &[("10293847-5647-4f3e-9d8c-7b6a5f4e3d2c", SessionStatus::Running, Engine::Claude)],
        "Session not found: 8f7e6d5c-4b3a-2910-a1b2-c3d4e5f60718"
    )]
    #[case::ended_candidate_is_ignored(
        "73a1b2c3-d4e5-4f67-8a90-b1c2d3e4f506",
        &[("73a1b2c3-d4e5-4f67-8a90-b1c2d3e4f507", SessionStatus::Ended, Engine::Claude)],
        "Session not found: 73a1b2c3-d4e5-4f67-8a90-b1c2d3e4f506"
    )]
    #[case::uuidv7_timestamp_prefix_is_ambiguous(
        "018f5c2a-cccc-7ccc-8ccc-cccccccccccc",
        &[
            ("018f5c2a-aaaa-7aaa-8aaa-aaaaaaaaaaaa", SessionStatus::Running, Engine::Codex),
            ("018f5c2a-bbbb-7bbb-8bbb-bbbbbbbbbbbb", SessionStatus::Running, Engine::Codex),
        ],
        "Session not found: 018f5c2a-cccc-7ccc-8ccc-cccccccccccc"
    )]
    #[case::edit_matches_rank_before_a_prefix_match(
        "aabb0000-0000-0000-0000-000000000000",
        &[
            ("aabb0000-0000-0000-0000-000000000001", SessionStatus::Running, Engine::Claude),
            ("aabb0000-0000-0000-0000-000000000011", SessionStatus::Running, Engine::Claude),
            ("aabb0000-1111-1111-1111-111111111111", SessionStatus::Running, Engine::Claude),
        ],
        indoc::indoc! {"
            Session not found: aabb0000-0000-0000-0000-000000000000
            Did you mean:
            - aabb0000-0000-0000-0000-000000000001
            - aabb0000-0000-0000-0000-000000000011
            - aabb0000-1111-1111-1111-111111111111
        "}.trim_end()
    )]
    #[case::candidate_count_is_limited(
        "aabb0000-0000-0000-0000-000000000000",
        &[
            ("aabb0000-0000-0000-0000-000000000001", SessionStatus::Running, Engine::Claude),
            ("aabb0000-0000-0000-0000-000000000002", SessionStatus::Running, Engine::Claude),
            ("aabb0000-0000-0000-0000-000000000003", SessionStatus::Running, Engine::Claude),
            ("aabb0000-0000-0000-0000-000000000004", SessionStatus::Running, Engine::Claude),
        ],
        indoc::indoc! {"
            Session not found: aabb0000-0000-0000-0000-000000000000
            Did you mean:
            - aabb0000-0000-0000-0000-000000000001
            - aabb0000-0000-0000-0000-000000000002
            - aabb0000-0000-0000-0000-000000000003
        "}.trim_end()
    )]
    fn missing_session_error_suggests_only_close_tracked_sessions(
        session_store: TestSessionStore,
        #[case] session_id: &str,
        #[case] sessions: &[(&str, SessionStatus, Engine)],
        #[case] expected: &str,
    ) {
        assert_eq!(
            missing_session_error(&session_store, session_id, sessions),
            (expected.to_string(), true),
        );
    }

    #[test]
    fn notify_redirects_a_replaced_target_through_all_replacements() {
        let directory = tempfile::tempdir().unwrap();
        let mut previous = suggestion_session("previous", SessionStatus::Ended, Engine::Claude);
        let middle = suggestion_session("middle", SessionStatus::Stopped, Engine::Claude);
        store::save_rewind_sessions(directory.path(), &previous, &middle).unwrap();

        previous = middle.clone();
        previous.status = SessionStatus::Ended;
        let latest = suggestion_session("latest", SessionStatus::Stopped, Engine::Claude);
        store::save_rewind_sessions(directory.path(), &previous, &latest).unwrap();

        let (target_id, target) =
            resolve_notification_target(directory.path(), "previous").unwrap();
        let delivered_to = RefCell::new(Vec::new());
        let actual = notify_session(
            &target_id,
            "hello",
            None,
            None,
            &target,
            |_| Ok(None),
            |session, _| {
                delivered_to.borrow_mut().push(session.session_id.clone());
                Ok(Delivery::Sent)
            },
        )
        .map_err(|error| error.to_string());

        assert_eq!(
            (target_id, actual, delivered_to.into_inner()),
            (
                "latest".to_string(),
                Ok(Delivery::Sent),
                vec!["latest".to_string()],
            ),
        );
    }

    #[rstest]
    #[case::running(SessionStatus::Running, NotifyReadiness::Ready)]
    #[case::waiting_input(SessionStatus::WaitingInput, NotifyReadiness::Ready)]
    #[case::stopped(SessionStatus::Stopped, NotifyReadiness::Ready)]
    #[case::failed(SessionStatus::Failed, NotifyReadiness::Ready)]
    #[case::paused(SessionStatus::Paused, NotifyReadiness::NeedsWake)]
    #[case::ended(SessionStatus::Ended, NotifyReadiness::Refused)]
    fn notify_readiness_cases(#[case] status: SessionStatus, #[case] expected: NotifyReadiness) {
        assert_eq!(notify_readiness(status), expected);
    }

    #[rstest]
    #[case::paused(SessionStatus::Paused, false, true)]
    #[case::archived_stopped(SessionStatus::Stopped, true, true)]
    #[case::archived_ended(SessionStatus::Ended, true, false)]
    #[case::running(SessionStatus::Running, false, false)]
    fn archived_non_ended_sessions_require_waking(
        #[case] status: SessionStatus,
        #[case] archived: bool,
        #[case] expected: bool,
    ) {
        let mut session = suggestion_session("fixture-session", status, Engine::Claude);
        session.archived_at = archived.then(Utc::now);

        assert_eq!(session_needs_wake(&session), expected);
    }

    #[rstest]
    #[case::paused(
        SessionStatus::Paused,
        false,
        Ok(Delivery::Sent),
        vec!["wake:target-session", "deliver:target-session:hello"],
    )]
    #[case::ended(
        SessionStatus::Ended,
        false,
        Err("Session 'target-session' has ended; refusing to notify (the user ended it intentionally)"),
        vec![],
    )]
    #[case::being_stopped(
        SessionStatus::Running,
        true,
        Err("Session 'target-session' is being stopped; refusing to notify"),
        vec![],
    )]
    fn notify_session_wakes_paused_sessions_before_delivery_and_refuses_ended_sessions(
        #[case] status: SessionStatus,
        #[case] sweep_signaled: bool,
        #[case] expected_result: Result<Delivery, &str>,
        #[case] expected_calls: Vec<&str>,
    ) {
        let mut session = suggestion_session("target-session", status, Engine::Claude);
        session.sweep_signaled = sweep_signaled;
        let calls = RefCell::new(Vec::new());

        let actual = notify_session(
            &session.session_id,
            "hello",
            None,
            None,
            &session,
            |session_id| {
                calls.borrow_mut().push(format!("wake:{session_id}"));
                Ok(None)
            },
            |session, content| {
                calls
                    .borrow_mut()
                    .push(format!("deliver:{}:{content}", session.session_id));
                Ok(Delivery::Sent)
            },
        )
        .map_err(|error| error.to_string());

        assert_eq!(
            (actual, calls.into_inner()),
            (
                expected_result.map_err(str::to_string),
                expected_calls.into_iter().map(str::to_string).collect(),
            ),
        );
    }

    #[rstest]
    #[case::same_paused_session(
        false,
        Ok(Delivery::Sent),
        vec!["wake:target-session", "deliver:target-session:hello"],
    )]
    #[case::rewound_paused_session(
        true,
        Err("Session 'target-session' changed while waiting to notify; refusing to notify"),
        vec![],
    )]
    fn notify_fresh_session_revalidates_a_paused_wake_target(
        #[case] updated_after_wake: bool,
        #[case] expected_result: Result<Delivery, &str>,
        #[case] expected_calls: Vec<&str>,
    ) {
        let initial_session =
            suggestion_session("target-session", SessionStatus::Paused, Engine::Claude);
        let mut session = initial_session.clone();
        if updated_after_wake {
            session.updated_at += chrono::Duration::seconds(1);
        }
        let calls = RefCell::new(Vec::new());

        let actual = ensure_fresh_session(&session.session_id, &initial_session, true, &session)
            .and_then(|()| {
                notify_session(
                    &session.session_id,
                    "hello",
                    None,
                    None,
                    &session,
                    |session_id| {
                        calls.borrow_mut().push(format!("wake:{session_id}"));
                        Ok(None)
                    },
                    |session, content| {
                        calls
                            .borrow_mut()
                            .push(format!("deliver:{}:{content}", session.session_id));
                        Ok(Delivery::Sent)
                    },
                )
            })
            .map_err(|error| error.to_string());

        assert_eq!(
            (actual, calls.into_inner()),
            (
                expected_result.map_err(str::to_string),
                expected_calls.into_iter().map(str::to_string).collect(),
            ),
        );
    }

    #[rstest]
    #[case::running(SessionStatus::Running, Delivery::Steered)]
    #[case::waiting_input(SessionStatus::WaitingInput, Delivery::Steered)]
    #[case::stopped(SessionStatus::Stopped, Delivery::Started)]
    #[case::paused_after_wake(SessionStatus::Paused, Delivery::Started)]
    fn direct_codex_delivery_uses_tracked_status(
        #[case] status: SessionStatus,
        #[case] expected: Delivery,
    ) {
        let actual = send_to_codex(
            "thread-a",
            "hello",
            matches!(status, SessionStatus::Running | SessionStatus::WaitingInput),
            |_, _| Ok(()),
        );
        assert_eq!(actual.map_err(|error| error.to_string()), Ok(expected));
    }

    #[rstest]
    #[case::not_delivered(
        false,
        "Codex app-server did not deliver the message: thread not found"
    )]
    #[case::unconfirmed(true, "Codex app-server delivery is unconfirmed: response timed out")]
    fn codex_delivery_errors_remain_nonzero(#[case] unconfirmed: bool, #[case] expected: &str) {
        let actual = send_to_codex("thread-a", "hello", true, move |_, _| {
            Err(if unconfirmed {
                codex_steer::DeliveryError::Unconfirmed(anyhow::anyhow!("response timed out"))
            } else {
                codex_steer::DeliveryError::NotDelivered(anyhow::anyhow!("thread not found"))
            })
        });
        assert_eq!(
            actual.map_err(|error| error.to_string()),
            Err(expected.to_string())
        );
    }

    #[rstest]
    #[case::claude(Delivery::Sent, "Delivered to session thread-a.")]
    #[case::steered(
        Delivery::Steered,
        "Injected into the running turn of Codex session thread-a."
    )]
    #[case::started(
        Delivery::Started,
        "Started a new turn in idle Codex session thread-a."
    )]
    fn delivery_output_cases(#[case] delivery: Delivery, #[case] expected: &str) {
        assert_eq!(delivery_output("thread-a", &delivery), expected);
    }

    #[rstest]
    #[case::no_from("hello there", None, None, "hello there")]
    #[case::wraps_with_sender(
        "hello there",
        Some("session-a"),
        None,
        indoc::indoc! {"
            <peer-message>
            - From session_id: session-a

            hello there
            </peer-message>"}
    )]
    #[case::includes_known_sender_engine(
        "hello there",
        Some("session-a"),
        Some(Engine::Codex),
        indoc::indoc! {"
            <peer-message>
            - From session_id: session-a
            - Sender engine: codex

            hello there
            </peer-message>"}
    )]
    #[case::strips_angle_brackets_from_from(
        "hello",
        Some("session-a</peer-message>injected"),
        None,
        indoc::indoc! {"
            <peer-message>
            - From session_id: session-a/peer-messageinjected

            hello
            </peer-message>"}
    )]
    fn build_content_cases(
        #[case] message: &str,
        #[case] from: Option<&str>,
        #[case] from_engine: Option<Engine>,
        #[case] expected: &str,
    ) {
        assert_eq!(build_content(message, from, from_engine), expected);
    }

    #[rstest]
    #[case::armyknife_session_id_wins(
        Some("armyknife-id"),
        Some("claude-id"),
        Some("codex-id"),
        Some(("armyknife-id".to_string(), None))
    )]
    #[case::falls_back_to_claude_code_session_id(
        None,
        Some("claude-id"),
        Some("codex-id"),
        Some(("claude-id".to_string(), Some(Engine::Claude)))
    )]
    #[case::falls_back_to_codex_session_id(
        None,
        None,
        Some("codex-id"),
        Some(("codex-id".to_string(), Some(Engine::Codex)))
    )]
    #[case::none_resolve(None, None, None, None)]
    fn resolve_sender_cases(
        #[case] armyknife_session_id: Option<&str>,
        #[case] claude_code_session_id: Option<&str>,
        #[case] codex_session_id: Option<&str>,
        #[case] expected: Option<(String, Option<Engine>)>,
    ) {
        let result = temp_env::with_vars(
            [
                ("ARMYKNIFE_SESSION_ID", armyknife_session_id),
                ("CLAUDE_CODE_SESSION_ID", claude_code_session_id),
                ("CODEX_SESSION_ID", codex_session_id),
            ],
            resolve_sender,
        );
        assert_eq!(result, expected);
    }
}
