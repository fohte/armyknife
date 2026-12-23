use anyhow::Result;

use crate::commands::agent::types::{Engine, Session};
use crate::infra::tmux::PaneProcessInfo;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ResumePidLookup {
    Matched(u32),
    Forked(Vec<u32>),
    SessionMismatch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ResumePidAction {
    UseResumePid(u32),
    LookupPane(Vec<u32>),
    Reject,
}

pub(super) fn resume_pid_action(lookup: Option<ResumePidLookup>) -> ResumePidAction {
    match lookup {
        Some(ResumePidLookup::Matched(pid)) => ResumePidAction::UseResumePid(pid),
        Some(ResumePidLookup::SessionMismatch) => ResumePidAction::Reject,
        Some(ResumePidLookup::Forked(pids)) => ResumePidAction::LookupPane(pids),
        None => ResumePidAction::LookupPane(Vec::new()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaneProcessIdentity {
    Confirmed,
    DifferentSession,
    Unknown,
}

fn pane_process_identity(
    engine: Engine,
    expected_session_id: &str,
    pane_session_id: Option<&str>,
    current_process_session_id: Option<&str>,
) -> PaneProcessIdentity {
    if engine != Engine::Claude {
        return match pane_session_id {
            Some(session_id) if session_id == expected_session_id => PaneProcessIdentity::Confirmed,
            Some(_) => PaneProcessIdentity::DifferentSession,
            None => PaneProcessIdentity::Unknown,
        };
    }

    match (pane_session_id, current_process_session_id) {
        (Some(pane), Some(process))
            if pane == expected_session_id && process == expected_session_id =>
        {
            PaneProcessIdentity::Confirmed
        }
        (Some(pane), Some(process))
            if process == expected_session_id && pane != expected_session_id =>
        {
            PaneProcessIdentity::Unknown
        }
        (Some(_), Some(process)) if process != expected_session_id => {
            PaneProcessIdentity::DifferentSession
        }
        _ => PaneProcessIdentity::Unknown,
    }
}

pub(super) fn resume_pid_matches_session(
    engine: Engine,
    expected: &str,
    current: Option<&str>,
) -> bool {
    engine != Engine::Claude || current.is_none_or(|current| current == expected)
}

pub(super) fn resolve_pane_process_pid(
    engine: Engine,
    expected_session_id: &str,
    pane_process: &PaneProcessInfo,
    candidates: impl IntoIterator<Item = (u32, Option<String>)>,
    forked_resume: bool,
) -> Result<Option<u32>> {
    let mut unknown_identity = None;
    for (pid, current_session_id) in candidates {
        match pane_process_identity(
            engine,
            expected_session_id,
            pane_process.session_id.as_deref(),
            current_session_id.as_deref(),
        ) {
            PaneProcessIdentity::Confirmed => return Ok(Some(pid)),
            PaneProcessIdentity::DifferentSession => {}
            PaneProcessIdentity::Unknown => {
                unknown_identity.get_or_insert((pid, current_session_id));
            }
        }
    }

    if let Some((pid, current_session_id)) = unknown_identity {
        if forked_resume {
            tracing::info!(
                event = "agent.sweep.forked_resume_pane_identity_unconfirmed",
                session = %expected_session_id,
                pane_session = ?pane_process.session_id,
                current_session = ?current_session_id,
                pid,
            );
        }
        return Err(anyhow::anyhow!(
            "Could not confirm that an agent process in the recorded pane belongs to the session"
        ));
    }

    Ok(None)
}

pub(super) fn unresolved_pane_lookup<T>(forked_resume: bool, reason: &str) -> Result<Option<T>> {
    if forked_resume {
        Err(anyhow::anyhow!(
            "Could not resolve a forked resume safely: {reason}"
        ))
    } else {
        Ok(None)
    }
}

pub(super) fn resolve_rejected_resume(
    session: &Session,
    registered_pid: impl FnOnce() -> Result<Option<u32>>,
) -> Result<Option<u32>> {
    if session.engine == Engine::Claude {
        return registered_pid();
    }
    Ok(None)
}

fn no_tmux_pid_resolution<T>(sweep_signaled: bool, forked_resume: bool) -> Result<Option<T>> {
    if sweep_signaled && !forked_resume {
        Ok(None)
    } else {
        Err(anyhow::anyhow!(
            "Could not resolve an agent process without a tmux pane or matching resume command"
        ))
    }
}

pub(super) fn resolve_pid_without_tmux_info(
    session: &Session,
    forked_resume: bool,
    registered_pid: impl FnOnce() -> Result<Option<u32>>,
) -> Result<Option<u32>> {
    if forked_resume {
        return no_tmux_pid_resolution(session.sweep_signaled, true);
    }
    if session.engine == Engine::Claude
        && let Some(pid) = registered_pid()?
    {
        return Ok(Some(pid));
    }
    no_tmux_pid_resolution(session.sweep_signaled, false)
}

pub(super) fn resolve_pid_without_pane_agent(
    session: &Session,
    forked_resume: bool,
    reason: &str,
    registered_pid: impl FnOnce() -> Result<Option<u32>>,
) -> Result<Option<u32>> {
    if session.engine == Engine::Claude
        && let Some(pid) = registered_pid()?
    {
        return Ok(Some(pid));
    }
    unresolved_pane_lookup(forked_resume, reason)
}

pub(super) fn resolve_paused_pids_after_resume_lookup(
    session: &Session,
    mut pids: Vec<u32>,
    rejected: bool,
    registered_pid: impl FnOnce() -> Result<Option<u32>>,
) -> Result<Option<Vec<u32>>> {
    if pids.is_empty() && session.engine == Engine::Claude {
        if let Some(pid) = registered_pid()? {
            pids.push(pid);
        } else if rejected || session.tmux_info.is_none() {
            return Ok(None);
        }
    } else if rejected && pids.is_empty() {
        return Ok(None);
    } else if pids.is_empty() && session.tmux_info.is_none() && !session.sweep_signaled {
        return Ok(None);
    }
    Ok(Some(pids))
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::types::TmuxInfo;
    use crate::infra::tmux::PaneProcessInfo;
    use rstest::rstest;

    #[rstest]
    #[case::claude_registry_matches(Engine::Claude, "session-alpha", Some("session-alpha"), true)]
    #[case::claude_registry_changed(Engine::Claude, "session-alpha", Some("session-beta"), false)]
    #[case::claude_registry_missing(Engine::Claude, "session-alpha", None, true)]
    #[case::codex_identity_unavailable(Engine::Codex, "session-alpha", None, true)]
    fn checks_resume_pid_session_identity(
        #[case] engine: Engine,
        #[case] expected: &str,
        #[case] current: Option<&str>,
        #[case] expected_match: bool,
    ) {
        assert_eq!(
            resume_pid_matches_session(engine, expected, current),
            expected_match,
        );
    }

    #[rstest]
    #[case::matched_resume_uses_resume_pid(
        Some(ResumePidLookup::Matched(4242)),
        ResumePidAction::UseResumePid(4242)
    )]
    #[case::forked_resume_uses_pane_lookup(
        Some(ResumePidLookup::Forked(vec![4242, 4343])),
        ResumePidAction::LookupPane(vec![4242, 4343])
    )]
    #[case::session_mismatch_rejects_pane_lookup(
        Some(ResumePidLookup::SessionMismatch),
        ResumePidAction::Reject
    )]
    #[case::no_resume_uses_pane_lookup(None, ResumePidAction::LookupPane(Vec::new()))]
    fn routes_resume_lookup_outcomes(
        #[case] lookup: Option<ResumePidLookup>,
        #[case] expected: ResumePidAction,
    ) {
        assert_eq!(resume_pid_action(lookup), expected);
    }

    #[rstest]
    #[case::claude_matches_both_identities(
        Engine::Claude,
        Some("session-cedar"),
        Some("session-cedar"),
        PaneProcessIdentity::Confirmed
    )]
    #[case::claude_pane_matches_different_process_session(
        Engine::Claude,
        Some("session-cedar"),
        Some("session-maple"),
        PaneProcessIdentity::DifferentSession
    )]
    #[case::claude_process_matches_different_pane_session(
        Engine::Claude,
        Some("session-maple"),
        Some("session-cedar"),
        PaneProcessIdentity::Unknown
    )]
    #[case::claude_both_identities_match_another_session(
        Engine::Claude,
        Some("session-maple"),
        Some("session-maple"),
        PaneProcessIdentity::DifferentSession
    )]
    #[case::claude_process_identity_unavailable(
        Engine::Claude,
        Some("session-cedar"),
        None,
        PaneProcessIdentity::Unknown
    )]
    #[case::pane_identity_unavailable(
        Engine::Claude,
        None,
        Some("session-cedar"),
        PaneProcessIdentity::Unknown
    )]
    #[case::codex_uses_recorded_pane_identity(
        Engine::Codex,
        Some("session-cedar"),
        None,
        PaneProcessIdentity::Confirmed
    )]
    fn resolves_pane_process_identity(
        #[case] engine: Engine,
        #[case] pane_session_id: Option<&str>,
        #[case] current_process_session_id: Option<&str>,
        #[case] expected: PaneProcessIdentity,
    ) {
        assert_eq!(
            pane_process_identity(
                engine,
                "session-cedar",
                pane_session_id,
                current_process_session_id,
            ),
            expected,
        );
    }

    #[rstest]
    #[case::confirmed_claude_descendant(
        Engine::Claude,
        Some("session-a"),
        vec![(4242, Some("session-a".to_string()))],
        Ok(Some(4242)),
    )]
    #[case::different_claude_session(
        Engine::Claude,
        Some("session-b"),
        vec![(4242, Some("session-b".to_string()))],
        Ok(None),
    )]
    #[case::confirmed_codex_pane(
        Engine::Codex,
        Some("session-a"),
        vec![(4242, None)],
        Ok(Some(4242)),
    )]
    fn resolves_pane_candidates(
        #[case] engine: Engine,
        #[case] pane_session_id: Option<&str>,
        #[case] candidates: Vec<(u32, Option<String>)>,
        #[case] expected: Result<Option<u32>, String>,
    ) {
        let pane = PaneProcessInfo {
            pane_id: "%1".to_string(),
            pane_pid: 100,
            session_id: pane_session_id.map(str::to_string),
        };

        assert_eq!(
            resolve_pane_process_pid(engine, "session-a", &pane, candidates, false)
                .map_err(|error| error.to_string()),
            expected,
        );
    }

    #[rstest]
    fn rejects_pane_candidates_with_unknown_claude_identity() {
        let pane = PaneProcessInfo {
            pane_id: "%1".to_string(),
            pane_pid: 100,
            session_id: Some("session-a".to_string()),
        };

        assert_eq!(
            resolve_pane_process_pid(
                Engine::Claude,
                "session-a",
                &pane,
                [(4242, None)],
                false,
            )
            .map_err(|error| error.to_string()),
            Err("Could not confirm that an agent process in the recorded pane belongs to the session".to_string()),
        );
    }

    #[rstest]
    #[case::no_shutdown_request(false, false, Err("Could not resolve an agent process without a tmux pane or matching resume command".to_string()))]
    #[case::shutdown_request_confirms_no_process(true, false, Ok(None))]
    #[case::forked_resume_remains_unresolved(true, true, Err("Could not resolve an agent process without a tmux pane or matching resume command".to_string()))]
    fn does_not_confirm_exit_without_tmux_identity(
        #[case] sweep_signaled: bool,
        #[case] forked_resume: bool,
        #[case] expected: Result<Option<u32>, String>,
    ) {
        assert_eq!(
            no_tmux_pid_resolution(sweep_signaled, forked_resume)
                .map_err(|error| error.to_string()),
            expected,
        );
    }

    #[rstest]
    #[case::registry_finds_claude(false, Ok(Some(4242)), Ok(Some(4242)))]
    #[case::registry_has_no_process(false, Ok(None), Err("Could not resolve an agent process without a tmux pane or matching resume command".to_string()))]
    #[case::shutdown_request_confirms_no_process(true, Ok(None), Ok(None))]
    #[case::registry_read_failed_after_shutdown_request(true, Err("registry unavailable"), Err("registry unavailable".to_string()))]
    fn resolves_a_stopped_claude_without_tmux_info_from_the_registry(
        #[case] sweep_signaled: bool,
        #[case] registered_pid: Result<Option<u32>, &'static str>,
        #[case] expected: Result<Option<u32>, String>,
    ) {
        let mut session = crate::commands::agent::test_support::deferred_stop_delegate();
        session.engine = Engine::Claude;
        session.tmux_info = None;
        session.sweep_signaled = sweep_signaled;

        assert_eq!(
            resolve_pid_without_tmux_info(&session, false, || {
                registered_pid.map_err(anyhow::Error::msg)
            })
            .map_err(|error| error.to_string()),
            expected,
        );
    }

    #[rstest]
    #[case::registry_finds_claude(false, Ok(Some(4242)), Ok(Some(4242)))]
    #[case::missing_pane_confirms_absence(false, Ok(None), Ok(None))]
    #[case::registry_read_failed(false, Err("registry unavailable"), Err("registry unavailable".to_string()))]
    #[case::forked_resume_stays_unresolved(true, Ok(None), Err("Could not resolve a forked resume safely: the recorded tmux pane and a matching resume process were not found".to_string()))]
    fn resolves_a_missing_recorded_pane_after_checking_claude_registry(
        #[case] forked_resume: bool,
        #[case] registered_pid: Result<Option<u32>, &'static str>,
        #[case] expected: Result<Option<u32>, String>,
    ) {
        let mut session = crate::commands::agent::test_support::deferred_stop_delegate();
        session.engine = Engine::Claude;
        session.tmux_info = Some(TmuxInfo {
            session_name: "fixture".to_string(),
            window_name: "fixture".to_string(),
            window_index: 0,
            pane_id: "%1".to_string(),
            socket_path: None,
        });

        assert_eq!(
            resolve_pid_without_pane_agent(
                &session,
                forked_resume,
                "the recorded tmux pane and a matching resume process were not found",
                || registered_pid.map_err(anyhow::Error::msg),
            )
            .map_err(|error| error.to_string()),
            expected,
        );
    }

    #[rstest]
    #[case::registry_finds_agent(Ok(Some(4242)), Ok(Some(4242)))]
    #[case::registry_has_no_agent(Ok(None), Ok(None))]
    #[case::registry_read_failed(Err("registry unavailable"), Err("registry unavailable".to_string()))]
    fn resolves_a_claude_session_without_an_agent_in_its_recorded_pane_from_registry(
        #[case] registered_pid: Result<Option<u32>, &'static str>,
        #[case] expected: Result<Option<u32>, String>,
    ) {
        let mut session = crate::commands::agent::test_support::deferred_stop_delegate();
        session.engine = Engine::Claude;
        session.tmux_info = Some(TmuxInfo {
            session_name: "fixture".to_string(),
            window_name: "fixture".to_string(),
            window_index: 0,
            pane_id: "%1".to_string(),
            socket_path: None,
        });

        assert_eq!(
            resolve_pid_without_pane_agent(
                &session,
                false,
                "no agent process was found in the recorded pane",
                || registered_pid.map_err(anyhow::Error::msg),
            )
            .map_err(|error| error.to_string()),
            expected,
        );
    }

    #[rstest]
    #[case::registry_finds_the_rejected_session(Ok(Some(4242)), Ok(Some(4242)))]
    #[case::registry_confirms_no_matching_process(Ok(None), Ok(None))]
    #[case::registry_read_failed(Err("registry unavailable"), Err("registry unavailable".to_string()))]
    fn resolves_rejected_resume_through_the_claude_registry(
        #[case] registered_pid: Result<Option<u32>, &'static str>,
        #[case] expected: Result<Option<u32>, String>,
    ) {
        let mut session = crate::commands::agent::test_support::deferred_stop_delegate();
        session.engine = Engine::Claude;

        assert_eq!(
            resolve_rejected_resume(&session, || { registered_pid.map_err(anyhow::Error::msg) })
                .map_err(|error| error.to_string()),
            expected,
        );
    }

    #[rstest]
    #[case::registry_finds_claude(Ok(Some(4242)), Ok(Some(vec![4242])))]
    #[case::registry_confirms_no_live_process(Ok(None), Ok(Some(vec![])))]
    #[case::registry_read_failed(Err("registry unavailable"), Err("registry unavailable".to_string()))]
    fn resolves_paused_claude_without_resume_arguments_from_the_registry(
        #[case] registered_pid: Result<Option<u32>, &'static str>,
        #[case] expected: Result<Option<Vec<u32>>, String>,
    ) {
        let mut session = crate::commands::agent::test_support::deferred_stop_delegate();
        session.engine = Engine::Claude;

        assert_eq!(
            resolve_paused_pids_after_resume_lookup(&session, Vec::new(), false, || {
                registered_pid.map_err(anyhow::Error::msg)
            })
            .map_err(|error| error.to_string()),
            expected,
        );
    }

    #[rstest]
    #[case::no_tmux_and_no_registry_entry(false, Ok(None), Ok(None))]
    #[case::rejected_resume_and_registry_match(true, Ok(Some(4242)), Ok(Some(vec![4242])))]
    #[case::rejected_resume_and_no_registry_match(true, Ok(None), Ok(None))]
    fn resolves_paused_rejected_or_tmuxless_claude_from_the_registry(
        #[case] rejected: bool,
        #[case] registered_pid: Result<Option<u32>, &'static str>,
        #[case] expected: Result<Option<Vec<u32>>, String>,
    ) {
        let mut session = crate::commands::agent::test_support::deferred_stop_delegate();
        session.engine = Engine::Claude;
        session.tmux_info = None;

        assert_eq!(
            resolve_paused_pids_after_resume_lookup(&session, Vec::new(), rejected, || {
                registered_pid.map_err(anyhow::Error::msg)
            })
            .map_err(|error| error.to_string()),
            expected,
        );
    }

    #[rstest]
    #[case::forked_lookup_stays_unresolved(
        true,
        Err("Could not resolve a forked resume safely: no agent process was found in the pane".to_string())
    )]
    #[case::ordinary_missing_process_is_confirmed_missing(false, Ok(None))]
    fn keeps_forked_pane_lookup_unresolved(
        #[case] forked_resume: bool,
        #[case] expected: Result<Option<u32>, String>,
    ) {
        assert_eq!(
            unresolved_pane_lookup::<u32>(forked_resume, "no agent process was found in the pane")
                .map_err(|error| error.to_string()),
            expected,
        );
    }
}
