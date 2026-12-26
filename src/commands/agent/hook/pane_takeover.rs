//! Binds a session to its tmux pane and ends the session it took the pane from.

use std::path::Path;

use chrono::Utc;

use super::session_lifecycle;
use super::side_effects::SideEffects;
use crate::commands::agent::store;
use crate::commands::agent::types::{Engine, SessionStatus};

pub(super) fn bind_session_to_pane(
    sessions_dir: &Path,
    pane_id: &str,
    session_id: &str,
    side_effects: &SideEffects,
) {
    // The option is the only record of which session had this pane, so read it first.
    let previous_session_id = side_effects.pane_session_id(pane_id);
    side_effects.set_pane_session_id(pane_id, session_id);
    if let Some(previous_session_id) = previous_session_id.filter(|id| id != session_id) {
        end_replaced_session(sessions_dir, pane_id, &previous_session_id, side_effects);
    }
}

/// Claude sessions are ended only when Paused; a new Codex thread confirms
/// that the previous Codex thread no longer owns the pane.
fn end_replaced_session(
    sessions_dir: &Path,
    pane_id: &str,
    session_id: &str,
    side_effects: &SideEffects,
) {
    // Unlike a direct load, the list leaves out archived and rewound sessions.
    let Ok(sessions) = store::list_all_sessions_from(sessions_dir) else {
        return;
    };
    let Some(mut session) = sessions
        .into_iter()
        .find(|session| session.session_id == session_id)
    else {
        return;
    };
    // Resuming a session elsewhere moves its record but leaves the old pane's option.
    if session
        .tmux_info
        .as_ref()
        .is_none_or(|info| info.pane_id != pane_id)
    {
        return;
    }

    if session.engine == Engine::Codex {
        if session.status != SessionStatus::Ended
            && let Err(error) = session_lifecycle::end_codex_session_in(
                &session.session_id,
                sessions_dir,
                side_effects,
            )
        {
            tracing::warn!(
                event = "agent.hook.codex_takeover_end_failed",
                session = %session.session_id,
                error = %error,
            );
        }
        return;
    }

    if session.status != SessionStatus::Paused {
        return;
    }

    session.status = SessionStatus::Ended;
    session.updated_at = Utc::now();
    if let Err(error) = store::save_session_to(sessions_dir, &session) {
        tracing::warn!(
            event = "agent.hook.pane_takeover_end_failed",
            session = %session.session_id,
            error = %error,
        );
        return;
    }
    crate::shared::cleanup::withdraw_ended_session_cards(sessions_dir, &session.session_id);
    side_effects.archive_tq_session(&session.session_id);
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::{Arc, Mutex};

    use rstest::rstest;
    use tempfile::TempDir;

    use super::super::pane_binding::Resolution;
    use super::super::side_effects::PaneBindingOperations;
    use super::super::tests::{TqArchiveContext, tq_archive_context};
    use super::*;
    use crate::commands::agent::test_support::expected_session_end_card_state;
    use crate::commands::agent::types::{HookInput, Session, TmuxInfo};

    /// The session option of a single pane.
    struct FakePane(Arc<Mutex<Option<String>>>);

    impl PaneBindingOperations for FakePane {
        fn resolve(
            &self,
            _input: &HookInput,
            _is_session_start: bool,
            cached_has_parent_agent: Option<bool>,
        ) -> Resolution {
            Resolution {
                pane_info: None,
                has_parent_agent: cached_has_parent_agent,
            }
        }

        fn session_id(&self, _pane_id: &str) -> Option<String> {
            self.0.lock().expect("pane option lock").clone()
        }

        fn set_session_id(&self, _pane_id: &str, session_id: &str) {
            *self.0.lock().expect("pane option lock") = Some(session_id.to_string());
        }

        fn current_socket_path(&self) -> anyhow::Result<Option<String>> {
            Ok(None)
        }
    }

    fn make_session(session_id: &str, pane_id: &str) -> Session {
        let now = Utc::now();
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
            cwd: std::path::PathBuf::from("/tmp/test"),
            transcript_path: None,
            tty: None,
            tmux_info: Some(TmuxInfo {
                session_name: "main".into(),
                window_name: "win".into(),
                window_index: 0,
                pane_id: pane_id.to_string(),
                socket_path: None,
            }),
            status: SessionStatus::Paused,
            created_at: now,
            updated_at: now,
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: BTreeSet::new(),
            pending_agent_task_ids: BTreeSet::new(),
            pending_permission_agent_ids: BTreeSet::new(),
            status_after_permission: None,
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            agent_status: None,
            agent_status_clear_pending: false,
            engine: Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    // Every case binds a session to pane `%42` while a session `old` is on record.
    #[rstest]
    #[case::paused_claude_owner_is_ended(
        (Engine::Claude, SessionStatus::Paused),
        "%42",
        Some("old"),
        "new",
        (SessionStatus::Ended, vec!["old".to_string()], Vec::<String>::new()),
        true,
    )]
    #[case::stopped_codex_owner_is_ended(
        (Engine::Codex, SessionStatus::Stopped),
        "%42",
        Some("old"),
        "new",
        (SessionStatus::Ended, vec!["old".to_string()], vec!["old".to_string()]),
        true,
    )]
    #[case::running_codex_owner_is_ended(
        (Engine::Codex, SessionStatus::Running),
        "%42",
        Some("old"),
        "new",
        (SessionStatus::Ended, vec!["old".to_string()], vec!["old".to_string()]),
        true,
    )]
    #[case::running_claude_owner_is_kept(
        (Engine::Claude, SessionStatus::Running),
        "%42",
        Some("old"),
        "new",
        (SessionStatus::Running, Vec::<String>::new(), Vec::<String>::new()),
        false,
    )]
    #[case::rebinding_the_same_session_keeps_it(
        (Engine::Claude, SessionStatus::Paused),
        "%42",
        Some("old"),
        "old",
        (SessionStatus::Paused, Vec::<String>::new(), Vec::<String>::new()),
        false,
    )]
    // A restarted tmux server hands out recorded pane IDs again, with no option set.
    #[case::unbound_pane_keeps_a_stale_claude_record(
        (Engine::Claude, SessionStatus::Paused),
        "%42",
        None,
        "new",
        (SessionStatus::Paused, Vec::<String>::new(), Vec::<String>::new()),
        false,
    )]
    #[case::unbound_pane_keeps_a_stale_codex_record(
        (Engine::Codex, SessionStatus::Stopped),
        "%42",
        None,
        "new",
        (SessionStatus::Stopped, Vec::<String>::new(), Vec::<String>::new()),
        false,
    )]
    #[case::another_owner_keeps_a_stale_record(
        (Engine::Codex, SessionStatus::Stopped),
        "%42",
        Some("other"),
        "new",
        (SessionStatus::Stopped, Vec::<String>::new(), Vec::<String>::new()),
        false,
    )]
    #[case::session_resumed_in_another_pane_is_kept(
        (Engine::Claude, SessionStatus::Paused),
        "%99",
        Some("old"),
        "new",
        (SessionStatus::Paused, Vec::<String>::new(), Vec::<String>::new()),
        false,
    )]
    fn bind_session_to_pane_cases(
        tq_archive_context: TqArchiveContext,
        #[case] engine_status: (Engine, SessionStatus),
        #[case] recorded_pane: &str,
        #[case] pane_option: Option<&str>,
        #[case] new_session_id: &str,
        #[case] expected: (SessionStatus, Vec<String>, Vec<String>),
        #[case] expected_cards_withdrawn: bool,
    ) {
        let TqArchiveContext {
            temp_dir,
            archived_calls,
            mut side_effects,
            session_end_cards,
        } = tq_archive_context;
        let mut session = make_session("old", recorded_pane);
        (session.engine, session.status) = engine_status;
        store::save_session_to(temp_dir.path(), &session).expect("save");
        session_end_cards.add_to(temp_dir.path(), "old");
        let removed = Arc::new(Mutex::new(Vec::<String>::new()));
        side_effects.removed_notification_groups = Some(removed.clone());
        let option = Arc::new(Mutex::new(pane_option.map(str::to_string)));
        side_effects.pane_binding = Some(Arc::new(FakePane(option.clone())));

        bind_session_to_pane(temp_dir.path(), "%42", new_session_id, &side_effects);

        let reloaded = store::load_session_from(temp_dir.path(), "old")
            .expect("load")
            .expect("session exists");
        let recorded = (
            option.lock().expect("pane option lock").clone(),
            reloaded.status,
            archived_calls.lock().expect("lock").clone(),
            removed.lock().expect("lock").clone(),
            crate::commands::agent::test_support::agent_card_state(temp_dir.path(), "old")
                .expect("cards should load"),
        );
        assert_eq!(
            recorded,
            (
                Some(new_session_id.to_string()),
                expected.0,
                expected.1,
                expected.2,
                expected_session_end_card_state(expected_cards_withdrawn),
            ),
        );
    }

    #[rstest]
    fn archived_codex_owner_is_ignored(tq_archive_context: TqArchiveContext) {
        let TqArchiveContext {
            temp_dir,
            archived_calls,
            mut side_effects,
            ..
        } = tq_archive_context;
        let archived_at = Utc::now();
        let mut session = make_session("archived-codex", "%42");
        session.engine = Engine::Codex;
        session.status = SessionStatus::Stopped;
        session.archived_at = Some(archived_at);
        store::save_session_to(temp_dir.path(), &session).expect("save");
        let removed = Arc::new(Mutex::new(Vec::<String>::new()));
        side_effects.removed_notification_groups = Some(removed.clone());
        side_effects.pane_binding = Some(Arc::new(FakePane(Arc::new(Mutex::new(Some(
            "archived-codex".to_string(),
        ))))));

        bind_session_to_pane(temp_dir.path(), "%42", "new-codex", &side_effects);

        let reloaded = store::load_session_from(temp_dir.path(), "archived-codex")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            (
                reloaded.status,
                reloaded.archived_at,
                archived_calls.lock().expect("lock").clone(),
                removed.lock().expect("lock").clone(),
            ),
            (
                SessionStatus::Stopped,
                Some(archived_at),
                Vec::<String>::new(),
                Vec::<String>::new(),
            ),
        );
    }

    #[test]
    fn missing_sessions_dir_is_noop() {
        let temp_dir = TempDir::new().expect("temp dir");
        let mut side_effects = SideEffects::none();
        side_effects.pane_binding = Some(Arc::new(FakePane(Arc::new(Mutex::new(Some(
            "old".to_string(),
        ))))));

        bind_session_to_pane(
            &temp_dir.path().join("does-not-exist"),
            "%42",
            "new",
            &side_effects,
        );
    }
}
