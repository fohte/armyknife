use std::path::Path;

use anyhow::Result;

use super::super::store;
use super::super::types::{ChildLaunchPermission, HookEvent, HookInput, Session};
use crate::shared::config::AgentConfig;

pub(super) fn can_check_stop(event: HookEvent, blocked_by_armyknife: bool) -> bool {
    event == HookEvent::Stop && !blocked_by_armyknife
}

pub(super) fn notify_if_unreported(
    session: &Session,
    input: &HookInput,
    sessions_dir: &Path,
    agent_config: &AgentConfig,
    mut notify: impl FnMut(&str, &str),
) -> Result<()> {
    if session.is_done(agent_config) {
        store::clear_deferred_stop(sessions_dir, &session.session_id)?;
        return Ok(());
    }

    let Some(parent_session_id) = session.ancestor_session_ids.last() else {
        return Ok(());
    };
    if session.child_launch != ChildLaunchPermission::Deny {
        store::clear_deferred_stop(sessions_dir, &session.session_id)?;
        return Ok(());
    }

    let busy = has_pending_work(session, input);
    if busy || session.is_waiting_on_others() {
        let has_reported = store::record_deferred_stop(
            sessions_dir,
            session,
            parent_session_id,
            session.updated_at,
        )?;
        if has_reported {
            // A wait ends the reporting turn, so this report must not cover the
            // Stop that follows it.
            if !busy {
                store::check_unreported_stop(
                    sessions_dir,
                    &session.session_id,
                    parent_session_id,
                    session.created_at,
                )?;
            }
            tracing::debug!(
                event = "agent.hook.unreported_stop.deferred_skipped",
                session = %session.session_id,
                parent_session = %parent_session_id,
                reason = "reported",
            );
        }
        return Ok(());
    }

    let has_reported = store::check_unreported_stop(
        sessions_dir,
        &session.session_id,
        parent_session_id,
        session.created_at,
    )?;
    if has_reported {
        tracing::debug!(
            event = "agent.hook.unreported_stop.skipped",
            session = %session.session_id,
            parent_session = %parent_session_id,
            reason = "reported",
        );
        return Ok(());
    }

    let Some(template) = agent_config.unreported_stop_notification.as_deref() else {
        tracing::info!(
            event = "agent.hook.unreported_stop.skipped",
            session = %session.session_id,
            parent_session = %parent_session_id,
            reason = "template_unconfigured",
        );
        return Ok(());
    };
    let final_message = input
        .last_assistant_message
        .as_deref()
        .filter(|message| !message.is_empty())
        .or(session.last_message.as_deref())
        .unwrap_or_default();
    let message = super::super::unreported_stop_notification::render(
        template,
        &session.session_id,
        final_message,
    );
    notify(parent_session_id, &message);
    Ok(())
}

fn has_pending_work(session: &Session, input: &HookInput) -> bool {
    session.has_pending_bg_tasks()
        || !input.background_tasks.is_empty()
        || !input.session_crons.is_empty()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use chrono::{DateTime, TimeZone, Utc};
    use indoc::indoc;
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::*;
    use crate::commands::agent::failed_stop_notification;
    use crate::commands::agent::store::{
        check_unreported_stop, insert_watch_web_peer_out_message_from,
        mark_watch_web_peer_out_message_delivered_from, record_deferred_stop,
        take_mature_deferred_stops,
    };
    use crate::commands::agent::test_support::{notify_after, wait_status};
    use crate::commands::agent::types::{
        AgentStatus, ChildLaunchPermission, Engine, SessionStatus,
    };
    use crate::shared::config::{AgentStatusConfig, AgentStatusState};

    const TEMPLATE: &str = indoc! {"
        <delegation-update>
        Session: {session_id}
        Last message: {last_message}
        </delegation-update>"
    };
    const FAILED_TEMPLATE: &str = indoc! {"
        <failed-stop>
        Session: {session_id}
        Error: {error}
        </failed-stop>"
    };

    #[rstest]
    #[case::eligible(HookEvent::Stop, false, true)]
    #[case::armyknife_blocked(HookEvent::Stop, true, false)]
    #[case::other_event(HookEvent::PreToolUse, false, false)]
    fn checks_only_unblocked_stop_events(
        #[case] event: HookEvent,
        #[case] blocked_by_armyknife: bool,
        #[case] expected: bool,
    ) {
        assert_eq!(can_check_stop(event, blocked_by_armyknife), expected);
    }

    #[rstest]
    #[case::claude(Engine::Claude)]
    #[case::codex(Engine::Codex)]
    fn sends_the_full_rendered_notification_to_the_direct_parent(
        #[case] engine: Engine,
        sessions_dir: TempDir,
    ) {
        let session = delegate_session(engine, "fixture-delegate", "fixture-parent");
        let calls = Arc::new(Mutex::new(Vec::new()));
        let calls_for_notify = Arc::clone(&calls);
        notify_if_unreported(
            &session,
            &stop_input(engine),
            sessions_dir.path(),
            &config(Some(TEMPLATE)),
            move |recipient, message| {
                calls_for_notify
                    .lock()
                    .unwrap()
                    .push((recipient.to_string(), message.to_string()));
            },
        )
        .unwrap();

        assert_eq!(
            *calls.lock().unwrap(),
            vec![(
                "fixture-parent".to_string(),
                indoc! {"
                    <delegation-update>
                    Session: fixture-delegate
                    Last message: I finished sample change.
                    </delegation-update>"
                }
                .to_string(),
            )],
        );
    }

    #[rstest]
    #[case::crit_review(Some("http://localhost:1234"), None, None, (0, 1))]
    #[case::draft_review(None, Some("fixture-review"), None, (0, 1))]
    #[case::unsettled_wait(None, None, Some(Some(false)), (0, 1))]
    #[case::settled_wait(None, None, Some(Some(true)), (1, 0))]
    #[case::unregistered_wait(None, None, Some(None), (1, 0))]
    fn holds_the_notification_while_the_delegate_waits_on_others(
        #[case] crit_url: Option<&str>,
        #[case] review_id: Option<&str>,
        #[case] wait_notified: Option<Option<bool>>,
        #[case] expected_sent_and_recorded: (usize, usize),
        #[values(Engine::Claude, Engine::Codex)] engine: Engine,
        sessions_dir: TempDir,
    ) {
        let mut session = delegate_session(engine, "fixture-delegate", "fixture-parent");
        session.crit_urls = crit_url.map(str::to_string).into_iter().collect();
        session.pending_human_review_ids = review_id.map(str::to_string).into_iter().collect();
        session.agent_status = wait_notified.map(|notified| wait_status("wait", notified));
        store::save_session_to(sessions_dir.path(), &session).unwrap();

        let mut sent = 0;
        notify_if_unreported(
            &session,
            &stop_input(engine),
            sessions_dir.path(),
            &config(Some(TEMPLATE)),
            |_, _| sent += 1,
        )
        .unwrap();
        let recorded = take_mature_deferred_stops(
            sessions_dir.path(),
            session.updated_at + chrono::Duration::minutes(30),
            notify_after(30),
        )
        .unwrap()
        .len();

        assert_eq!((sent, recorded), expected_sent_and_recorded);
    }

    #[rstest]
    fn a_report_before_a_wait_does_not_cover_the_stop_after_it(sessions_dir: TempDir) {
        let mut session = delegate_session(Engine::Claude, "fixture-delegate", "fixture-parent");
        insert_watch_web_peer_out_message_from(
            sessions_dir.path(),
            &session.session_id,
            "fixture-parent",
            "A report before the wait.",
            at(12, 0),
            false,
        )
        .unwrap();
        session.crit_urls = vec!["http://localhost:1234".to_string()];

        let mut sent = 0;
        let mut stop = |session: &Session| {
            notify_if_unreported(
                session,
                &stop_input(Engine::Claude),
                sessions_dir.path(),
                &config(Some(TEMPLATE)),
                |_, _| sent += 1,
            )
            .unwrap();
        };
        stop(&session);
        session.crit_urls.clear();
        stop(&session);

        assert_eq!(sent, 1);
    }

    #[rstest]
    #[case::done_without_pending_work(false, false)]
    #[case::done_with_pending_work_and_existing_deferred_stop(true, true)]
    fn does_not_notify_or_keep_a_deferred_stop_for_done_status(
        #[case] has_pending_work: bool,
        #[case] has_existing_deferred_stop: bool,
        sessions_dir: TempDir,
    ) {
        let mut session = delegate_session(Engine::Codex, "fixture-delegate", "fixture-parent");
        session.agent_status = Some(AgentStatus {
            kind: "finished_work".to_string(),
            note: "The sample work is complete.".to_string(),
            set_at: None,
            wait: None,
        });
        if has_pending_work {
            session
                .pending_bg_task_ids
                .insert("fixture-bg-task".to_string());
        }
        if has_existing_deferred_stop {
            record_deferred_stop(sessions_dir.path(), &session, "fixture-parent", at(9, 0))
                .unwrap();
        }

        let mut agent_config = config(Some(TEMPLATE));
        agent_config.statuses.insert(
            "finished_work".to_string(),
            AgentStatusConfig {
                state: AgentStatusState::Done,
            },
        );
        let mut notifications = Vec::new();
        notify_if_unreported(
            &session,
            &stop_input(Engine::Codex),
            sessions_dir.path(),
            &agent_config,
            |recipient, message| notifications.push((recipient.to_string(), message.to_string())),
        )
        .unwrap();
        let deferred =
            take_mature_deferred_stops(sessions_dir.path(), at(10, 0), notify_after(30)).unwrap();

        assert_eq!(
            (notifications, deferred),
            (Vec::<(String, String)>::new(), Vec::new()),
        );
    }

    #[rstest]
    #[case::claude(Engine::Claude)]
    #[case::codex(Engine::Codex)]
    fn stop_hook_sends_the_full_rendered_notification_to_the_direct_parent(
        #[case] engine: Engine,
        sessions_dir: TempDir,
    ) {
        let mut session = delegate_session(engine, "fixture-delegate", "fixture-parent");
        session.status = SessionStatus::Running;
        store::save_session_to(sessions_dir.path(), &session).unwrap();

        let calls = Arc::new(Mutex::new(Vec::new()));
        let calls_for_notify = Arc::clone(&calls);
        let agent_config = config(Some(TEMPLATE));
        let notify_hook =
            move |_: HookEvent, session: &Session, input: &HookInput, sessions_dir: &Path| {
                notify_if_unreported(
                    session,
                    input,
                    sessions_dir,
                    &agent_config,
                    |recipient, message| {
                        calls_for_notify
                            .lock()
                            .unwrap()
                            .push((recipient.to_string(), message.to_string()));
                    },
                )
            };
        let result = super::super::process_hook_event_impl_with_env_and_parent_notification(
            HookEvent::Stop,
            stop_input(engine),
            sessions_dir.path(),
            &super::super::side_effects::SideEffects::none(),
            None,
            crate::shared::env_var::EnvVars::default(),
            notify_hook,
        )
        .unwrap();

        assert_eq!(
            (result, calls.lock().unwrap().clone()),
            (
                super::super::ProcessResult::SessionSaved,
                vec![(
                    "fixture-parent".to_string(),
                    indoc! {"
                        <delegation-update>
                        Session: fixture-delegate
                        Last message: I finished sample change.
                        </delegation-update>"
                    }
                    .to_string(),
                )],
            ),
        );
    }

    #[rstest]
    #[case::claude(Engine::Claude)]
    #[case::codex(Engine::Codex)]
    fn sends_failed_stop_notification_to_the_direct_parent(
        #[case] engine: Engine,
        sessions_dir: TempDir,
    ) {
        let session = delegate_session(engine, "fixture-delegate", "fixture-parent");
        let mut calls = Vec::new();
        let notified = failed_stop_notification::notify_if_failed(
            &session,
            None,
            "Synthetic request failure.",
            sessions_dir.path(),
            &failed_config(Some(FAILED_TEMPLATE)),
            |recipient, message| calls.push((recipient.to_string(), message.to_string())),
        );

        assert_eq!(
            (notified, calls),
            (
                true,
                vec![(
                    "fixture-parent".to_string(),
                    indoc! {"
                        <failed-stop>
                        Session: fixture-delegate
                        Error: Synthetic request failure.
                        </failed-stop>"
                    }
                    .to_string(),
                )],
            ),
        );
    }

    #[rstest]
    fn skips_failed_stop_notification_when_the_template_is_unset(sessions_dir: TempDir) {
        let session = delegate_session(Engine::Claude, "fixture-delegate", "fixture-parent");
        let mut calls = Vec::new();
        let notified = failed_stop_notification::notify_if_failed(
            &session,
            None,
            "Synthetic request failure.",
            sessions_dir.path(),
            &failed_config(None),
            |recipient, message| calls.push((recipient.to_string(), message.to_string())),
        );

        assert_eq!((notified, calls), (false, Vec::<(String, String)>::new()));
    }

    #[rstest]
    fn does_not_notify_for_a_subagent_stop_failure(sessions_dir: TempDir) {
        let session = delegate_session(Engine::Claude, "fixture-delegate", "fixture-parent");
        let mut calls = Vec::new();
        let notified = failed_stop_notification::notify_if_failed(
            &session,
            Some("fixture-agent"),
            "Synthetic request failure.",
            sessions_dir.path(),
            &failed_config(Some(FAILED_TEMPLATE)),
            |recipient, message| calls.push((recipient.to_string(), message.to_string())),
        );

        assert_eq!((notified, calls), (false, Vec::<(String, String)>::new()));
    }

    #[rstest]
    fn error_notification_clears_an_existing_deferred_stop(sessions_dir: TempDir) {
        let session = delegate_session(Engine::Claude, "fixture-delegate", "fixture-parent");
        store::save_session_to(sessions_dir.path(), &session).unwrap();
        record_deferred_stop(sessions_dir.path(), &session, "fixture-parent", at(9, 0)).unwrap();

        let mut calls = Vec::new();
        let notified = failed_stop_notification::notify_if_failed(
            &session,
            None,
            "Synthetic request failure.",
            sessions_dir.path(),
            &failed_config(Some(FAILED_TEMPLATE)),
            |recipient, message| calls.push((recipient.to_string(), message.to_string())),
        );
        let deferred =
            take_mature_deferred_stops(sessions_dir.path(), at(9, 31), notify_after(30)).unwrap();

        assert_eq!(
            (notified, calls, deferred),
            (
                true,
                vec![(
                    "fixture-parent".to_string(),
                    indoc! {"
                        <failed-stop>
                        Session: fixture-delegate
                        Error: Synthetic request failure.
                        </failed-stop>"
                    }
                    .to_string(),
                )],
                Vec::new(),
            ),
        );
    }

    #[rstest]
    fn still_notifies_when_deferred_stop_cleanup_fails(sessions_dir: TempDir) {
        let mut session = delegate_session(Engine::Claude, "fixture-delegate", "fixture-parent");
        session.session_id = "fictional/invalid".to_string();
        let mut calls = Vec::new();
        let notified = failed_stop_notification::notify_if_failed(
            &session,
            None,
            "Synthetic request failure.",
            sessions_dir.path(),
            &failed_config(Some(FAILED_TEMPLATE)),
            |recipient, message| calls.push((recipient.to_string(), message.to_string())),
        );

        assert_eq!(
            (notified, calls),
            (
                true,
                vec![(
                    "fixture-parent".to_string(),
                    indoc! {"
                        <failed-stop>
                        Session: fictional/invalid
                        Error: Synthetic request failure.
                        </failed-stop>"
                    }
                    .to_string(),
                )],
            ),
        );
    }

    #[test]
    fn stop_failure_hook_sends_error_notification() {
        let sessions_dir = tempfile::tempdir().unwrap();
        let mut session = delegate_session(Engine::Claude, "fixture-delegate", "fixture-parent");
        session.status = SessionStatus::Running;
        store::save_session_to(sessions_dir.path(), &session).unwrap();

        let input: HookInput = serde_json::from_value(serde_json::json!({
            "session_id": "fixture-delegate",
            "cwd": "/fictional/repo",
            "engine": "claude",
            "error": "rate_limit",
            "error_details": "429 Too Many Requests",
            "last_assistant_message": "API Error: Rate limit reached",
        }))
        .unwrap();
        let mut events = Vec::new();
        let mut calls = Vec::new();
        let result = super::super::process_hook_event_impl_with_env_and_parent_notification(
            HookEvent::StopFailure,
            input,
            sessions_dir.path(),
            &super::super::side_effects::SideEffects::none(),
            None,
            crate::shared::env_var::EnvVars::default(),
            |event, session, input, sessions_dir| {
                events.push(event);
                failed_stop_notification::notify_if_failed(
                    session,
                    input.agent_id.as_deref(),
                    &failed_stop_notification::error_from_hook_input(input),
                    sessions_dir,
                    &failed_config(Some(FAILED_TEMPLATE)),
                    |recipient, message| calls.push((recipient.to_string(), message.to_string())),
                );
                Ok(())
            },
        )
        .unwrap();

        assert_eq!(
            (result, events, calls),
            (
                super::super::ProcessResult::SessionSaved,
                vec![HookEvent::StopFailure],
                vec![(
                    "fixture-parent".to_string(),
                    indoc! {"
                        <failed-stop>
                        Session: fixture-delegate
                        Error: rate_limit: 429 Too Many Requests
                        </failed-stop>"
                    }
                    .to_string(),
                )],
            ),
        );
    }

    #[rstest]
    #[case::details_preferred(
        Some("429 Too Many Requests"),
        Some("API Error: rate limited"),
        Some("rate_limit"),
        "rate_limit: 429 Too Many Requests"
    )]
    #[case::empty_details_uses_rendered_message(
        Some(""),
        Some("API Error: rate limited"),
        Some("rate_limit"),
        "rate_limit: API Error: rate limited"
    )]
    #[case::rendered_message_without_details(
        None,
        Some("API Error: rate limited"),
        Some("rate_limit"),
        "rate_limit: API Error: rate limited"
    )]
    #[case::details_without_error_type(Some("Request failed"), None, None, "Request failed")]
    #[case::error_type_without_message(None, None, Some("rate_limit"), "rate_limit")]
    #[case::unknown_when_all_fields_are_missing(None, None, None, "Unknown error")]
    fn selects_available_stop_failure_error_content(
        #[case] error_details: Option<&str>,
        #[case] last_assistant_message: Option<&str>,
        #[case] error: Option<&str>,
        #[case] expected: &str,
    ) {
        let input: HookInput = serde_json::from_value(serde_json::json!({
            "session_id": "fixture-delegate",
            "cwd": "/fictional/repo",
            "error": error,
            "error_details": error_details,
            "last_assistant_message": last_assistant_message,
        }))
        .unwrap();

        assert_eq!(
            failed_stop_notification::error_from_hook_input(&input),
            expected
        );
    }

    #[rstest]
    #[case::delivered(false)]
    #[case::failed(true)]
    fn does_not_notify_after_a_parent_report(#[case] failed: bool, sessions_dir: TempDir) {
        let session = delegate_session(Engine::Claude, "fixture-delegate", "fixture-parent");
        insert_watch_web_peer_out_message_from(
            sessions_dir.path(),
            &session.session_id,
            "fixture-parent",
            "A fictional report.",
            at(12, 0),
            failed,
        )
        .unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let calls_for_notify = Arc::clone(&calls);
        notify_if_unreported(
            &session,
            &stop_input(Engine::Claude),
            sessions_dir.path(),
            &config(Some(TEMPLATE)),
            move |recipient, message| {
                calls_for_notify
                    .lock()
                    .unwrap()
                    .push((recipient.to_string(), message.to_string()));
            },
        )
        .unwrap();

        assert_eq!(*calls.lock().unwrap(), Vec::<(String, String)>::new());
    }

    #[rstest]
    #[case::parent_instruction_delivered(false, false, false, true)]
    #[case::parent_instruction_failed(true, false, false, false)]
    #[case::failed_instruction_redelivered(true, true, false, true)]
    #[case::report_after_parent_instruction(false, false, true, false)]
    fn reports_after_parent_instructions_define_the_stop_boundary(
        #[case] parent_instruction_failed: bool,
        #[case] redeliver_parent_instruction: bool,
        #[case] report_after_parent_instruction: bool,
        #[case] expected_notification: bool,
        sessions_dir: TempDir,
    ) {
        let mut session = delegate_session(Engine::Claude, "fixture-delegate", "fixture-parent");
        let first_check = check_unreported_stop(
            sessions_dir.path(),
            &session.session_id,
            "fixture-parent",
            session.created_at,
        )
        .unwrap();
        insert_watch_web_peer_out_message_from(
            sessions_dir.path(),
            &session.session_id,
            "fixture-parent",
            "A fictional report.",
            at(11, 0),
            false,
        )
        .unwrap();
        let parent_instruction_id = insert_watch_web_peer_out_message_from(
            sessions_dir.path(),
            "fixture-parent",
            &session.session_id,
            "A fictional follow-up instruction.",
            at(12, 0),
            parent_instruction_failed,
        )
        .unwrap();
        if report_after_parent_instruction {
            insert_watch_web_peer_out_message_from(
                sessions_dir.path(),
                &session.session_id,
                "fixture-parent",
                "A fictional follow-up report.",
                at(13, 0),
                false,
            )
            .unwrap();
        }

        session
            .pending_bg_task_ids
            .insert("fixture-task".to_string());
        notify_if_unreported(
            &session,
            &stop_input(Engine::Claude),
            sessions_dir.path(),
            &config(Some(TEMPLATE)),
            |_, _| {},
        )
        .unwrap();
        session.pending_bg_task_ids.clear();
        if redeliver_parent_instruction {
            mark_watch_web_peer_out_message_delivered_from(
                sessions_dir.path(),
                parent_instruction_id,
                at(14, 0),
            )
            .unwrap();
        }

        let calls = Arc::new(Mutex::new(Vec::new()));
        let calls_for_notify = Arc::clone(&calls);
        notify_if_unreported(
            &session,
            &stop_input(Engine::Claude),
            sessions_dir.path(),
            &config(Some(TEMPLATE)),
            move |recipient, message| {
                calls_for_notify
                    .lock()
                    .unwrap()
                    .push((recipient.to_string(), message.to_string()));
            },
        )
        .unwrap();

        let expected_calls = if expected_notification {
            vec![(
                "fixture-parent".to_string(),
                indoc! {"
                        <delegation-update>
                        Session: fixture-delegate
                        Last message: I finished sample change.
                        </delegation-update>"
                }
                .to_string(),
            )]
        } else {
            Vec::<(String, String)>::new()
        };
        assert_eq!(
            (first_check, calls.lock().unwrap().clone()),
            (false, expected_calls),
        );
    }

    #[rstest]
    fn counts_a_report_sent_before_a_deferred_stop_and_ignores_the_previous_turn(
        sessions_dir: TempDir,
    ) {
        let session = delegate_session(Engine::Claude, "fixture-delegate", "fixture-parent");
        insert_watch_web_peer_out_message_from(
            sessions_dir.path(),
            &session.session_id,
            "fixture-parent",
            "A report from the previous turn.",
            at(11, 0),
            false,
        )
        .unwrap();
        check_unreported_stop(
            sessions_dir.path(),
            &session.session_id,
            "fixture-parent",
            session.created_at,
        )
        .unwrap();
        insert_watch_web_peer_out_message_from(
            sessions_dir.path(),
            &session.session_id,
            "fixture-parent",
            "A report before the deferred stop.",
            at(12, 0),
            false,
        )
        .unwrap();
        let mut deferred_session = session.clone();
        deferred_session
            .pending_bg_task_ids
            .insert("fixture-task".to_string());
        notify_if_unreported(
            &deferred_session,
            &stop_input(Engine::Claude),
            sessions_dir.path(),
            &config(Some(TEMPLATE)),
            |_, _| {},
        )
        .unwrap();
        deferred_session.pending_bg_task_ids.clear();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let calls_for_notify = Arc::clone(&calls);
        notify_if_unreported(
            &deferred_session,
            &stop_input(Engine::Claude),
            sessions_dir.path(),
            &config(Some(TEMPLATE)),
            move |recipient, message| {
                calls_for_notify
                    .lock()
                    .unwrap()
                    .push((recipient.to_string(), message.to_string()));
            },
        )
        .unwrap();

        assert_eq!(*calls.lock().unwrap(), Vec::<(String, String)>::new());
    }

    #[rstest]
    #[case::no_parent(None, ChildLaunchPermission::Deny)]
    #[case::child_launch_allowed(Some("fixture-parent"), ChildLaunchPermission::Allow)]
    fn skips_sessions_that_are_not_delegates(
        #[case] parent: Option<&str>,
        #[case] child_launch: ChildLaunchPermission,
        sessions_dir: TempDir,
    ) {
        let mut session = delegate_session(Engine::Claude, "fixture-delegate", "fixture-parent");
        session.ancestor_session_ids = parent.into_iter().map(str::to_string).collect();
        session.child_launch = child_launch;
        let calls = Arc::new(Mutex::new(Vec::new()));
        let calls_for_notify = Arc::clone(&calls);
        notify_if_unreported(
            &session,
            &stop_input(Engine::Claude),
            sessions_dir.path(),
            &config(Some(TEMPLATE)),
            move |recipient, message| {
                calls_for_notify
                    .lock()
                    .unwrap()
                    .push((recipient.to_string(), message.to_string()));
            },
        )
        .unwrap();

        assert_eq!(*calls.lock().unwrap(), Vec::<(String, String)>::new());
    }

    #[rstest]
    #[case::background_tasks(true, false)]
    #[case::session_crons(false, true)]
    fn pending_work_does_not_advance_the_report_boundary(
        #[case] background_tasks: bool,
        #[case] session_crons: bool,
        sessions_dir: TempDir,
    ) {
        let session_without_report =
            delegate_session(Engine::Claude, "fixture-pending-delegate", "fixture-parent");
        let input = stop_input_with_pending_work(Engine::Claude, background_tasks, session_crons);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let calls_for_notify = Arc::clone(&calls);
        notify_if_unreported(
            &session_without_report,
            &input,
            sessions_dir.path(),
            &config(Some(TEMPLATE)),
            move |recipient, message| {
                calls_for_notify
                    .lock()
                    .unwrap()
                    .push((recipient.to_string(), message.to_string()));
            },
        )
        .unwrap();

        let session_with_report = delegate_session(
            Engine::Claude,
            "fixture-reported-delegate",
            "fixture-parent",
        );
        insert_watch_web_peer_out_message_from(
            sessions_dir.path(),
            &session_with_report.session_id,
            "fixture-parent",
            "A report before the pending check.",
            at(12, 0),
            false,
        )
        .unwrap();
        let calls_for_pending = Arc::clone(&calls);
        notify_if_unreported(
            &session_with_report,
            &input,
            sessions_dir.path(),
            &config(Some(TEMPLATE)),
            |recipient, message| {
                calls_for_pending
                    .lock()
                    .unwrap()
                    .push((recipient.to_string(), message.to_string()));
            },
        )
        .unwrap();
        let calls_for_next_stop = Arc::clone(&calls);
        notify_if_unreported(
            &session_with_report,
            &stop_input(Engine::Claude),
            sessions_dir.path(),
            &config(Some(TEMPLATE)),
            move |recipient, message| {
                calls_for_next_stop
                    .lock()
                    .unwrap()
                    .push((recipient.to_string(), message.to_string()));
            },
        )
        .unwrap();

        assert_eq!(*calls.lock().unwrap(), Vec::<(String, String)>::new());
    }

    #[rstest]
    fn records_a_codex_stop_held_for_a_background_task(sessions_dir: TempDir) {
        let mut session = delegate_session(Engine::Codex, "fixture-delegate", "fixture-parent");
        session
            .pending_bg_task_ids
            .insert("fixture-bg-task".to_string());
        store::save_session_to(sessions_dir.path(), &session).unwrap();

        notify_if_unreported(
            &session,
            &stop_input(Engine::Codex),
            sessions_dir.path(),
            &config(Some(TEMPLATE)),
            |_, _| panic!("a pending background task must defer this notification"),
        )
        .unwrap();
        let matured = store::take_mature_deferred_stops(
            sessions_dir.path(),
            session.updated_at + chrono::Duration::minutes(30),
            notify_after(30),
        )
        .unwrap();

        assert_eq!(
            matured,
            vec![store::DeferredStop {
                session_id: "fixture-delegate".to_string(),
                parent_session_id: "fixture-parent".to_string(),
                stopped_at: session.updated_at,
                last_message: session.last_message,
            }],
        );
    }

    #[rstest]
    fn a_background_report_before_a_repeated_deferred_stop_clears_the_sweep_record(
        sessions_dir: TempDir,
    ) {
        let mut session = delegate_session(Engine::Codex, "fixture-delegate", "fixture-parent");
        session.updated_at = at(12, 0);
        session
            .pending_bg_task_ids
            .insert("fixture-bg-task".to_string());
        store::save_session_to(sessions_dir.path(), &session).unwrap();
        notify_if_unreported(
            &session,
            &stop_input(Engine::Codex),
            sessions_dir.path(),
            &config(Some(TEMPLATE)),
            |_, _| panic!("a pending background task must defer this notification"),
        )
        .unwrap();
        insert_watch_web_peer_out_message_from(
            sessions_dir.path(),
            &session.session_id,
            "fixture-parent",
            "A fictional progress update.",
            at(12, 5),
            false,
        )
        .unwrap();

        session.updated_at = at(12, 10);
        notify_if_unreported(
            &session,
            &stop_input(Engine::Codex),
            sessions_dir.path(),
            &config(Some(TEMPLATE)),
            |_, _| panic!("a pending background task must not notify immediately"),
        )
        .unwrap();
        let mature =
            store::take_mature_deferred_stops(sessions_dir.path(), at(12, 40), notify_after(30))
                .unwrap();

        assert_eq!(mature, Vec::new());
    }

    #[rstest]
    fn a_non_deferred_stop_sends_immediately_and_sweep_does_not_repeat_it(sessions_dir: TempDir) {
        let session = delegate_session(Engine::Claude, "fixture-delegate", "fixture-parent");
        store::save_session_to(sessions_dir.path(), &session).unwrap();
        let mut input = stop_input(Engine::Claude);
        input.last_assistant_message = None;
        let mut notifications = Vec::new();
        notify_if_unreported(
            &session,
            &input,
            sessions_dir.path(),
            &config(Some(TEMPLATE)),
            |recipient, message| notifications.push((recipient.to_string(), message.to_string())),
        )
        .unwrap();
        let sweep_notifications = store::take_mature_deferred_stops(
            sessions_dir.path(),
            session.updated_at + chrono::Duration::minutes(31),
            notify_after(30),
        )
        .unwrap();

        assert_eq!(
            (notifications, sweep_notifications),
            (
                vec![(
                    "fixture-parent".to_string(),
                    indoc! {"
                        <delegation-update>
                        Session: fixture-delegate
                        Last message: A stale previous message.
                        </delegation-update>"
                    }
                    .to_string(),
                )],
                Vec::new(),
            ),
        );
    }

    #[rstest]
    fn does_not_send_without_a_template_and_records_the_check(sessions_dir: TempDir) {
        let session = delegate_session(Engine::Claude, "fixture-delegate", "fixture-parent");
        let calls = Arc::new(Mutex::new(Vec::new()));
        let calls_for_notify = Arc::clone(&calls);
        notify_if_unreported(
            &session,
            &stop_input(Engine::Claude),
            sessions_dir.path(),
            &config(None),
            move |recipient, message| {
                calls_for_notify
                    .lock()
                    .unwrap()
                    .push((recipient.to_string(), message.to_string()));
            },
        )
        .unwrap();

        insert_watch_web_peer_out_message_from(
            sessions_dir.path(),
            &session.session_id,
            "fixture-parent",
            "A fictional report after the first check.",
            at(12, 1)
                .checked_add_signed(chrono::Duration::seconds(30))
                .unwrap(),
            false,
        )
        .unwrap();
        notify_if_unreported(
            &session,
            &stop_input(Engine::Claude),
            sessions_dir.path(),
            &config(Some(TEMPLATE)),
            |recipient, message| {
                calls
                    .lock()
                    .unwrap()
                    .push((recipient.to_string(), message.to_string()));
            },
        )
        .unwrap();

        assert_eq!(*calls.lock().unwrap(), Vec::<(String, String)>::new());
    }

    #[rstest]
    #[case::absent(None)]
    #[case::empty(Some(""))]
    fn renders_the_session_message_when_the_stop_payload_has_none(
        #[case] input_message: Option<&str>,
        sessions_dir: TempDir,
    ) {
        let mut session = delegate_session(Engine::Claude, "fixture-delegate", "fixture-parent");
        session.last_message = Some("Saved final response.".to_string());
        let mut input = stop_input(Engine::Claude);
        input.last_assistant_message = input_message.map(str::to_string);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let calls_for_notify = Arc::clone(&calls);
        notify_if_unreported(
            &session,
            &input,
            sessions_dir.path(),
            &config(Some(TEMPLATE)),
            move |recipient, message| {
                calls_for_notify
                    .lock()
                    .unwrap()
                    .push((recipient.to_string(), message.to_string()));
            },
        )
        .unwrap();

        assert_eq!(
            *calls.lock().unwrap(),
            vec![(
                "fixture-parent".to_string(),
                indoc! {"
                    <delegation-update>
                    Session: fixture-delegate
                    Last message: Saved final response.
                    </delegation-update>"
                }
                .to_string(),
            )],
        );
    }

    #[fixture]
    fn sessions_dir() -> TempDir {
        let sessions_dir = tempfile::tempdir().unwrap();
        for session_id in [
            "fixture-delegate",
            "fixture-parent",
            "fixture-pending-delegate",
            "fixture-reported-delegate",
        ] {
            store::save_session_to(
                sessions_dir.path(),
                &delegate_session(Engine::Claude, session_id, "fixture-parent"),
            )
            .unwrap();
        }
        sessions_dir
    }

    fn config(template: Option<&str>) -> AgentConfig {
        AgentConfig {
            unreported_stop_notification: template.map(str::to_string),
            ..AgentConfig::default()
        }
    }

    fn failed_config(template: Option<&str>) -> AgentConfig {
        AgentConfig {
            failed_stop_notification: template.map(str::to_string),
            ..AgentConfig::default()
        }
    }

    fn delegate_session(engine: Engine, session_id: &str, parent_id: &str) -> Session {
        Session {
            session_id: session_id.to_string(),
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: "/fictional/repo".into(),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status: SessionStatus::Stopped,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: at(10, 0),
            updated_at: at(12, 0),
            last_prompted_at: None,
            last_message: Some("A stale previous message.".to_string()),
            current_tool: None,
            current_tool_name: None,
            label: None,
            work_type: None,
            vibe_enabled: false,
            launched_with_vibe: false,
            work_type_pinned: false,
            child_launch: ChildLaunchPermission::Deny,
            ancestor_session_ids: vec!["fixture-root".to_string(), parent_id.to_string()],
            pending_bg_task_ids: Default::default(),
            pending_agent_task_ids: Default::default(),
            pending_permission_agent_ids: Default::default(),
            status_after_permission: None,
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            engine,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    fn stop_input(engine: Engine) -> HookInput {
        serde_json::from_value(serde_json::json!({
            "session_id": "fixture-delegate",
            "cwd": "/fictional/repo",
            "engine": match engine {
                Engine::Claude => "claude",
                Engine::Codex => "codex",
            },
            "last_assistant_message": "I finished <sample> change.",
        }))
        .unwrap()
    }

    fn stop_input_with_pending_work(
        engine: Engine,
        background_tasks: bool,
        session_crons: bool,
    ) -> HookInput {
        serde_json::from_value(serde_json::json!({
            "session_id": "fixture-delegate",
            "cwd": "/fictional/repo",
            "engine": match engine {
                Engine::Claude => "claude",
                Engine::Codex => "codex",
            },
            "background_tasks": if background_tasks {
                serde_json::json!([{ "id": "fixture-task", "type": "shell" }])
            } else {
                serde_json::json!([])
            },
            "session_crons": if session_crons {
                serde_json::json!([{ "id": "fixture-cron" }])
            } else {
                serde_json::json!([])
            },
        }))
        .unwrap()
    }

    fn at(hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 6, 1, hour, minute, 0).unwrap()
    }
}
