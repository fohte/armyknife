//! Finds the tmux pane a hook event belongs to.
//!
//! The pane is normally reachable by walking the hook process's ancestry,
//! since the agent CLI runs inside the pane and spawns the hook as a child.
//! Codex breaks that link: when a shared `codex app-server` daemon is
//! listening on its control socket, the TUI in the pane is a thin client and
//! the agent loop -- hooks included -- runs inside the daemon, which launchd
//! started outside any pane's process tree. In that case, the session ID in
//! the hook payload is matched against the option written by the launcher.

use std::path::Path;

use anyhow::Result;

use crate::commands::agent::pane::process::{
    has_parent_agent_process, pane_has_live_agent_process,
};
use crate::commands::agent::store;
use crate::commands::agent::types::{
    Engine, HookInput, TMUX_SESSION_OPTION, TMUX_SESSION_OPTION_LEGACY,
};
use crate::infra::process::ProcessSnapshot;
use crate::infra::tmux::{self, PaneInfo, PaneInfoWithOption};

/// Serialize pane ownership updates with retention cleanup's fresh ownership check.
pub(super) fn with_session_wake_lock<T>(
    sessions_dir: &Path,
    session_id: &str,
    operation: impl FnOnce() -> T,
) -> Result<T> {
    let _wake_lock = store::lock_session_for_wake(sessions_dir, session_id)?;
    Ok(operation())
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Resolution {
    pub(super) pane_info: Option<PaneInfo>,
    pub(super) has_parent_agent: Option<bool>,
}

#[derive(Clone, Copy)]
enum ParentAgentResolution {
    Check,
    Cached(Option<bool>),
}

/// Resolves the hook's pane through process ancestry or its explicit session binding.
pub(super) fn resolve(
    input: &HookInput,
    is_session_start: bool,
    cached_has_parent_agent: Option<bool>,
) -> Resolution {
    resolve_with(
        input.engine,
        &input.session_id,
        std::process::id(),
        if is_session_start {
            ParentAgentResolution::Check
        } else {
            ParentAgentResolution::Cached(cached_has_parent_agent)
        },
        tmux::get_pane_info_and_pid_by_pid,
        has_parent_agent_process,
        find_by_session_option,
    )
}

fn resolve_with(
    engine: Engine,
    session_id: &str,
    pid: u32,
    parent_agent_resolution: ParentAgentResolution,
    get_pane_info: impl FnOnce(u32) -> Option<(PaneInfo, u32)>,
    has_parent_agent: impl FnOnce(u32, u32) -> Option<bool>,
    find_by_session: impl FnOnce(&str) -> Option<PaneInfo>,
) -> Resolution {
    if let Some((pane, pane_pid)) = get_pane_info(pid) {
        let has_parent_agent = match parent_agent_resolution {
            ParentAgentResolution::Check | ParentAgentResolution::Cached(None) => {
                has_parent_agent(pid, pane_pid)
            }
            ParentAgentResolution::Cached(Some(state)) => Some(state),
        };
        return Resolution {
            pane_info: (!has_parent_agent.unwrap_or(true)).then_some(pane),
            has_parent_agent,
        };
    }

    if engine == Engine::Codex {
        let pane_info = find_by_session(session_id);
        let has_parent_agent = match parent_agent_resolution {
            ParentAgentResolution::Check if pane_info.is_some() => Some(false),
            ParentAgentResolution::Check => None,
            ParentAgentResolution::Cached(Some(state)) => Some(state),
            ParentAgentResolution::Cached(None) if pane_info.is_some() => Some(false),
            ParentAgentResolution::Cached(None) => None,
        };
        return Resolution {
            pane_info: if has_parent_agent == Some(false) {
                pane_info
            } else {
                None
            },
            has_parent_agent,
        };
    }

    Resolution {
        pane_info: None,
        has_parent_agent: match parent_agent_resolution {
            ParentAgentResolution::Check => None,
            ParentAgentResolution::Cached(Some(state)) => Some(state),
            ParentAgentResolution::Cached(None) => None,
        },
    }
}

/// Detects a reused pane so its inherited launch environment cannot pin a new session.
pub(super) fn has_other_session_on_pane(
    sessions_dir: &Path,
    session_id: &str,
    pane_id: &str,
) -> bool {
    let Ok(sessions) = store::list_all_sessions_from(sessions_dir) else {
        return false;
    };

    sessions.into_iter().any(|session| {
        session.session_id != session_id
            && session
                .tmux_info
                .as_ref()
                .is_some_and(|info| info.pane_id == pane_id)
    })
}

fn find_by_session_option(session_id: &str) -> Option<PaneInfo> {
    let panes = tmux::list_all_panes_with_option(TMUX_SESSION_OPTION, TMUX_SESSION_OPTION_LEGACY);
    if !panes
        .iter()
        .any(|pane| pane.option_value.as_deref() == Some(session_id))
    {
        return None;
    }

    let snapshot = ProcessSnapshot::capture()?;
    let pane_id = unique_live_pane_for_session(&panes, session_id, |pane_id| {
        tmux::get_pane_pid(pane_id).is_some_and(|pane_pid| {
            pane_has_live_agent_process(pane_pid, Engine::Codex, Some(&snapshot))
        })
    })?;

    tmux::get_pane_info_by_pane_id(pane_id)
}

fn unique_live_pane_for_session<'a>(
    panes: &'a [PaneInfoWithOption],
    session_id: &str,
    mut has_live_codex: impl FnMut(&str) -> bool,
) -> Option<&'a str> {
    let mut matches = panes
        .iter()
        .filter(|pane| pane.option_value.as_deref() == Some(session_id))
        .filter(|pane| has_live_codex(&pane.pane_id));
    let pane_id = &matches.next()?.pane_id;
    if matches.next().is_some() {
        tracing::warn!(
            event = "agent.hook.pane_binding.ambiguous",
            session_id,
            "multiple Codex panes carry this session ID"
        );
        return None;
    }

    Some(pane_id)
}

#[cfg(test)]
mod tests {
    use super::{
        ParentAgentResolution, Resolution, resolve_with, unique_live_pane_for_session,
        with_session_wake_lock,
    };
    use crate::commands::agent::types::Engine;
    use crate::infra::tmux::{PaneInfo, PaneInfoWithOption};
    use rstest::{fixture, rstest};
    use std::path::Path;

    #[fixture]
    fn panes_with_session_options() -> Vec<PaneInfoWithOption> {
        vec![
            pane_with_option("%wrapper", "session-a"),
            pane_with_option("%shell", "session-a"),
            pane_with_option("%other", "session-b"),
        ]
    }

    fn pane_with_option(pane_id: &str, option_value: &str) -> PaneInfoWithOption {
        PaneInfoWithOption {
            session_name: "main".to_string(),
            window_index: 0,
            pane_index: 0,
            pane_id: pane_id.to_string(),
            option_value: Some(option_value.to_string()),
        }
    }

    #[test]
    fn pane_binding_operation_holds_the_session_wake_lock() {
        let temp_dir = tempfile::TempDir::new().expect("session directory should be created");
        let session_id = "fixture-session";

        let lock_exists_during_operation =
            with_session_wake_lock(temp_dir.path(), session_id, || {
                wake_lock_exists(temp_dir.path(), session_id)
            })
            .expect("wake lock should be acquired");
        let lock_exists_after_operation = wake_lock_exists(temp_dir.path(), session_id);

        assert_eq!(
            (lock_exists_during_operation, lock_exists_after_operation),
            (true, false),
        );
    }

    fn wake_lock_exists(sessions_dir: &Path, session_id: &str) -> bool {
        crate::commands::agent::store::open_connection(sessions_dir)
            .expect("database should open")
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM session_store_meta WHERE key = ?1)",
                [format!("wake-lock:{session_id}")],
                |row| row.get(0),
            )
            .expect("wake lock should be queried")
    }

    fn pane_info() -> PaneInfo {
        PaneInfo {
            session_name: "session-main".to_string(),
            window_name: "window-main".to_string(),
            window_index: 0,
            pane_id: "%12".to_string(),
        }
    }

    #[rstest]
    #[case::nested_agent_is_not_bound(true, None)]
    #[case::direct_agent_keeps_pane_binding(false, Some(pane_info()))]
    fn ancestry_pane_binding_cases(
        #[case] has_parent_agent: bool,
        #[case] expected: Option<PaneInfo>,
    ) {
        let mut ancestry_arguments = None;
        let result = resolve_with(
            Engine::Claude,
            "session-example",
            123,
            ParentAgentResolution::Check,
            |_| Some((pane_info(), 100)),
            |hook_pid, pane_pid| {
                ancestry_arguments = Some((hook_pid, pane_pid));
                Some(has_parent_agent)
            },
            |_| None,
        );

        assert_eq!(
            (
                result.pane_info,
                result.has_parent_agent,
                ancestry_arguments,
            ),
            (expected, Some(has_parent_agent), Some((123, 100))),
        );
    }

    #[rstest]
    #[case::snapshot_failure_is_unresolved(None)]
    #[case::nested_agent_is_unresolved(Some(true))]
    fn session_start_pane_binding_requires_a_known_direct_agent(
        #[case] has_parent_agent: Option<bool>,
    ) {
        assert_eq!(
            resolve_with(
                Engine::Claude,
                "session-example",
                123,
                ParentAgentResolution::Check,
                |_| Some((pane_info(), 100)),
                |_, _| has_parent_agent,
                |_| None,
            ),
            Resolution {
                pane_info: None,
                has_parent_agent,
            },
        );
    }

    #[rstest]
    #[case::cached_direct_agent(Some(false), None, Some(pane_info()), Some(false), false)]
    #[case::cached_nested_agent(Some(true), None, None, Some(true), false)]
    #[case::missing_direct_agent(None, Some(false), Some(pane_info()), Some(false), true)]
    #[case::missing_nested_agent(None, Some(true), None, Some(true), true)]
    #[case::missing_classification_is_retried(None, None, None, None, true)]
    fn non_session_start_reuses_known_state_and_retries_unclassified_state(
        #[case] cached_has_parent_agent: Option<bool>,
        #[case] checked_has_parent_agent: Option<bool>,
        #[case] expected_pane: Option<PaneInfo>,
        #[case] expected_state: Option<bool>,
        #[case] expected_ancestry_check: bool,
    ) {
        let mut ancestry_was_checked = false;
        let mut pane_lookup_count = 0;
        let result = resolve_with(
            Engine::Claude,
            "session-example",
            123,
            ParentAgentResolution::Cached(cached_has_parent_agent),
            |_| {
                pane_lookup_count += 1;
                Some((pane_info(), 100))
            },
            |_, _| {
                ancestry_was_checked = true;
                checked_has_parent_agent
            },
            |_| None,
        );

        assert_eq!(
            (
                result.pane_info,
                result.has_parent_agent,
                ancestry_was_checked,
                pane_lookup_count,
            ),
            (expected_pane, expected_state, expected_ancestry_check, 1,),
        );
    }

    #[test]
    fn codex_without_ancestry_pane_uses_session_option_lookup() {
        let expected = pane_info();
        assert_eq!(
            resolve_with(
                Engine::Codex,
                "session-example",
                123,
                ParentAgentResolution::Cached(None),
                |_| None,
                |_, _| Some(false),
                |session_id| (session_id == "session-example").then(|| expected.clone()),
            ),
            Resolution {
                pane_info: Some(expected),
                has_parent_agent: Some(false),
            },
        );
    }

    #[rstest]
    #[case::direct_classification(Some(false), Some(false), Some(pane_info()))]
    #[case::nested_classification(Some(true), Some(true), None)]
    #[case::unclassified_session_option_resolves_directly(None, Some(false), Some(pane_info()))]
    fn codex_session_option_pane_requires_a_direct_classification(
        #[case] cached_has_parent_agent: Option<bool>,
        #[case] expected_has_parent_agent: Option<bool>,
        #[case] expected_pane_info: Option<PaneInfo>,
    ) {
        let expected = pane_info();
        assert_eq!(
            resolve_with(
                Engine::Codex,
                "session-example",
                123,
                ParentAgentResolution::Cached(cached_has_parent_agent),
                |_| None,
                |_, _| Some(false),
                |session_id| (session_id == "session-example").then(|| expected.clone()),
            ),
            Resolution {
                pane_info: expected_pane_info,
                has_parent_agent: expected_has_parent_agent,
            },
        );
    }

    #[test]
    fn codex_session_start_records_a_session_option_pane_as_direct() {
        let expected = pane_info();
        assert_eq!(
            resolve_with(
                Engine::Codex,
                "session-example",
                123,
                ParentAgentResolution::Check,
                |_| None,
                |_, _| Some(true),
                |session_id| (session_id == "session-example").then(|| expected.clone()),
            ),
            Resolution {
                pane_info: Some(expected),
                has_parent_agent: Some(false),
            },
        );
    }

    #[rstest]
    #[case::wrapper_codex_and_stale_shell(vec!["%wrapper"], Some("%wrapper"))]
    #[case::stale_shell_only(Vec::new(), None)]
    #[case::multiple_live_codex_panes(vec!["%wrapper", "%shell"], None)]
    #[case::different_session_only(vec!["%other"], None)]
    fn unique_live_pane_cases(
        panes_with_session_options: Vec<PaneInfoWithOption>,
        #[case] live_pane_ids: Vec<&str>,
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(
            unique_live_pane_for_session(&panes_with_session_options, "session-a", |pane_id| {
                live_pane_ids.contains(&pane_id)
            }),
            expected,
        );
    }
}
