//! Resumes sessions whose registered wait is over, by saving a message for the
//! redelivery pass to deliver.

use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;
use indoc::formatdoc;

use super::super::bg;
use super::super::store;
use super::super::types::{
    AgentStatus, AgentWait, ObservedTarget, Session, SessionStatus, WaitTarget,
};
use super::super::wait::{LiveSource, Lookup, Progress, StateSource, is_over};

/// What a check found out about one session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Checked {
    /// To be looked at again; holds the URLs of the pull requests still waited on.
    Pending(Vec<String>),
    Notified,
    /// The session was no longer stopped on the checked wait once it was done.
    NotWaiting,
}

/// The status of `session` while it holds a wait it has not been told is over,
/// whether or not it is stopped on it.
pub(super) fn unnotified_wait(session: &Session) -> Option<&AgentStatus> {
    if session.archived_at.is_some() || session.status == SessionStatus::Ended {
        return None;
    }
    session
        .agent_status
        .as_ref()
        .filter(|status| status.wait.as_ref().is_some_and(|wait| !wait.notified))
}

/// The status of `session` if it is stopped on a wait it has not been told is over.
pub(super) fn waiting_status(session: &Session) -> Option<&AgentStatus> {
    unnotified_wait(session).filter(|_| {
        matches!(
            session.status,
            SessionStatus::Stopped | SessionStatus::Paused
        )
    })
}

/// Checks every session that waits, and returns how many were found done waiting.
pub(super) async fn check_all_waits(sessions_dir: &Path, dry_run: bool) -> Result<usize> {
    let sessions = store::list_all_sessions_from(sessions_dir)?;
    let checked = check_waits(sessions_dir, &sessions, dry_run, &LiveSource, save_message).await;
    Ok(checked
        .values()
        .filter(|checked| **checked == Checked::Notified)
        .count())
}

/// Saves `message` for the redelivery pass to deliver to the session.
pub(super) fn save_message(session_id: &str, message: &str) -> Result<()> {
    bg::save_undelivered(session_id, message, None)
}

/// Checks the sessions among `sessions` that wait, and saves a message for each
/// whose wait is over.
pub(super) async fn check_waits(
    sessions_dir: &Path,
    sessions: &[Session],
    dry_run: bool,
    source: &impl StateSource,
    save_message: impl Fn(&str, &str) -> Result<()>,
) -> HashMap<String, Checked> {
    let waiting = sessions
        .iter()
        .filter_map(|session| {
            let status = waiting_status(session)?;
            Some((session, status, status.wait.as_ref()?))
        })
        .collect::<Vec<_>>();
    let mut queries = Vec::new();
    let mut tasks = Vec::new();
    for target in waiting.iter().flat_map(|(_, _, wait)| &wait.targets) {
        if let Some(query) = target.github_query() {
            if !queries.contains(&query) {
                queries.push(query);
            }
        } else if let WaitTarget::TqTask { number } = target
            && !tasks.contains(number)
        {
            tasks.push(*number);
        }
    }
    let lookup = Lookup::fetch(source, &queries, &tasks).await;

    let mut checked = HashMap::new();
    for (session, status, wait) in waiting {
        let id = session.session_id.as_str();
        let targets = &wait.targets;
        let progress = targets
            .iter()
            .map(|target| lookup.progress(target, status.set_at, &session.created_pr_urls))
            .collect::<Vec<_>>();
        let pending = || {
            Checked::Pending(
                targets
                    .iter()
                    .zip(&progress)
                    .filter(|(_, progress)| {
                        matches!(progress, Progress::Pending | Progress::Unknown)
                    })
                    .filter_map(|(target, _)| target.pull_request_url())
                    .collect(),
            )
        };
        let mut last = wait.observed.clone();
        last.resize_with(targets.len(), ObservedTarget::default);
        let observed = targets
            .iter()
            .zip(&progress)
            .zip(&last)
            .map(|((target, progress), last)| lookup.observe(target, *progress, last))
            .collect::<Vec<_>>();
        let outcome = if !is_over(&progress) {
            if !dry_run
                && observed != last
                && let Err(error) = update_wait(sessions_dir, id, status, |wait| {
                    wait.observed = observed;
                    Ok(())
                })
            {
                tracing::warn!(
                    event = "agent.sweep.wait_observation_save_failed",
                    session = %id,
                    error = %format!("{error:#}"),
                );
            }
            pending()
        } else if dry_run {
            tracing::info!(event = "agent.sweep.dry_run_resume_settled_wait", session = %id);
            eprintln!("[armyknife] agent sweep (dry-run): would resume {id} after its wait");
            Checked::Notified
        } else {
            let message = settled_message(targets, &progress, &status.note);
            let notified = update_wait(sessions_dir, id, status, |wait| {
                save_message(id, &message)?;
                wait.observed = observed;
                wait.notified = true;
                Ok(())
            });
            match notified {
                Ok(true) => {
                    tracing::info!(event = "agent.sweep.settled_wait_notified", session = %id);
                    Checked::Notified
                }
                Ok(false) => Checked::NotWaiting,
                Err(error) => {
                    tracing::warn!(
                        event = "agent.sweep.settled_wait_notify_failed",
                        session = %id,
                        error = %format!("{error:#}"),
                    );
                    pending()
                }
            }
        };
        checked.insert(id.to_string(), outcome);
    }
    checked
}

/// Applies `update` to the session's wait and saves it, unless the session's status
/// is no longer the one that was checked.
fn update_wait(
    sessions_dir: &Path,
    session_id: &str,
    checked_status: &AgentStatus,
    update: impl FnOnce(&mut AgentWait) -> Result<()>,
) -> Result<bool> {
    let lock = store::lock_session_for_update(sessions_dir, session_id)?;
    let Some(mut session) = lock.load()? else {
        return Ok(false);
    };
    if waiting_status(&session).map(AgentStatus::without_observed)
        != Some(checked_status.without_observed())
    {
        return Ok(false);
    }
    let Some(wait) = session
        .agent_status
        .as_mut()
        .and_then(|status| status.wait.as_mut())
    else {
        return Ok(false);
    };
    update(wait)?;
    lock.save(&session)?;
    Ok(true)
}

/// Titles are left out, as anyone who can open an issue can write them.
fn settled_message(targets: &[WaitTarget], progress: &[Progress], note: &str) -> String {
    let results = targets
        .iter()
        .zip(progress)
        .map(|(target, progress)| format!("{target} {}", progress.label()))
        .collect::<Vec<_>>()
        .join(", ");
    let next = if progress.iter().any(|progress| progress.needs_decision()) {
        "Some of it will not settle as things stand, so decide how to proceed."
    } else {
        "Continue the work you were waiting to do."
    };
    formatdoc! {"
        <armyknife-wait-settled>
        Your wait is over: {results}.
        Your note: {note}
        {next}
        </armyknife-wait-settled>"}
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use chrono::{DateTime, TimeDelta, Utc};
    use indoc::indoc;
    use rstest::rstest;
    use tempfile::TempDir;

    use super::super::super::wait::testing::{
        FakeSource, changes_requested_pull_request, merge_target, observed, pull_request, query,
    };
    use super::*;
    use crate::infra::github::IssueOrPrState;

    const URL_2: &str = "https://github.com/example-org/sample/pull/2";

    fn status(targets: &[u64], notified: bool) -> AgentStatus {
        AgentStatus {
            kind: "wait".to_string(),
            note: "waiting for the sample".to_string(),
            set_at: None,
            wait: Some(AgentWait {
                targets: targets.iter().copied().map(merge_target).collect(),
                observed: Vec::new(),
                notified,
            }),
        }
    }

    /// `status` with targets observed to be `progress` far.
    fn with_observed(mut status: AgentStatus, progress: &[Progress]) -> AgentStatus {
        if let Some(wait) = status.wait.as_mut() {
            wait.observed = progress.iter().copied().map(observed).collect();
        }
        status
    }

    fn session(status: SessionStatus, agent_status: AgentStatus) -> Session {
        let timestamp = Utc::now();
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: "fixture".to_string(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: BTreeSet::new(),
            cwd: PathBuf::from("/tmp/worktree"),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status,
            created_at: timestamp,
            updated_at: timestamp,
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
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
            agent_status: Some(agent_status),
            agent_status_clear_pending: true,
            engine: Default::default(),
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    /// `#1` is merged, `#2` open, `#3` closed without merging and `#4` had changes
    /// requested at the Unix epoch.
    fn source() -> FakeSource {
        FakeSource(Lookup {
            github: HashMap::from([
                (query(1), pull_request(IssueOrPrState::Merged)),
                (query(2), pull_request(IssueOrPrState::Open)),
                (query(3), pull_request(IssueOrPrState::Closed)),
                (
                    query(4),
                    changes_requested_pull_request(DateTime::UNIX_EPOCH),
                ),
            ]),
            ..Lookup::default()
        })
    }

    /// What one check returned, saved for delivery, and left on the session.
    #[derive(Debug, PartialEq)]
    struct Run {
        checked: HashMap<String, Checked>,
        messages: Vec<String>,
        status: Option<AgentStatus>,
    }

    /// Checks `seen`, while the record holds `stored`.
    async fn run(seen: &Session, stored: &Session, dry_run: bool) -> Run {
        run_saving(seen, stored, dry_run, true).await
    }

    /// `saved` is whether the message can be saved.
    async fn run_saving(seen: &Session, stored: &Session, dry_run: bool, saved: bool) -> Run {
        let dir = TempDir::new().expect("temporary directory should be created");
        store::save_session_to(dir.path(), stored).expect("session should be saved");
        let messages = RefCell::new(Vec::new());
        let checked = check_waits(
            dir.path(),
            std::slice::from_ref(seen),
            dry_run,
            &source(),
            |_, message| {
                anyhow::ensure!(saved, "message cannot be saved");
                messages.borrow_mut().push(message.to_string());
                Ok(())
            },
        )
        .await;
        Run {
            checked,
            messages: messages.into_inner(),
            status: store::load_session_from(dir.path(), "fixture")
                .expect("session should load")
                .expect("session should exist")
                .agent_status,
        }
    }

    fn outcome(checked: Checked) -> HashMap<String, Checked> {
        HashMap::from([("fixture".to_string(), checked)])
    }

    #[rstest]
    #[case::all_merged(
        &[1],
        &[Progress::Merged],
        indoc! {"
            <armyknife-wait-settled>
            Your wait is over: example-org/sample#1 merged.
            Your note: waiting for the sample
            Continue the work you were waiting to do.
            </armyknife-wait-settled>"}
    )]
    #[case::one_cannot_settle(
        &[2, 3],
        &[Progress::Pending, Progress::ClosedWithoutMerging],
        indoc! {"
            <armyknife-wait-settled>
            Your wait is over: example-org/sample#2 still pending, example-org/sample#3 closed without merging.
            Your note: waiting for the sample
            Some of it will not settle as things stand, so decide how to proceed.
            </armyknife-wait-settled>"}
    )]
    #[tokio::test]
    async fn saves_a_message_once_the_wait_is_over(
        #[case] targets: &[u64],
        #[case] progress: &[Progress],
        #[case] message: &str,
    ) {
        let waiting = session(SessionStatus::Paused, status(targets, false));

        assert_eq!(
            run(&waiting, &waiting, false).await,
            Run {
                checked: outcome(Checked::Notified),
                messages: vec![message.to_string()],
                status: Some(with_observed(status(targets, true), progress)),
            },
        );
    }

    #[tokio::test]
    async fn resumes_an_approval_wait_once_changes_are_requested() {
        let approval = |number| WaitTarget::PullRequestApproval {
            owner: "example-org".to_string(),
            repo: "sample".to_string(),
            number,
        };
        let waits = |notified| AgentStatus {
            set_at: Some(DateTime::UNIX_EPOCH - TimeDelta::seconds(1)),
            wait: Some(AgentWait {
                targets: vec![approval(2), approval(4)],
                observed: Vec::new(),
                notified,
            }),
            ..status(&[], notified)
        };
        let waiting = session(SessionStatus::Stopped, waits(false));
        let message = indoc! {"
            <armyknife-wait-settled>
            Your wait is over: example-org/sample#2 still pending, example-org/sample#4 changes requested.
            Your note: waiting for the sample
            Some of it will not settle as things stand, so decide how to proceed.
            </armyknife-wait-settled>"};

        assert_eq!(
            run(&waiting, &waiting, false).await,
            Run {
                checked: outcome(Checked::Notified),
                messages: vec![message.to_string()],
                status: Some(with_observed(
                    waits(true),
                    &[Progress::Pending, Progress::ChangesRequested],
                )),
            },
        );
    }

    /// Waits for `#2`, still pending, and `#4`, with changes requested at the
    /// Unix epoch, having created `#<created>`.
    fn merge_waiting(created: u64, set_at: Option<i64>, notified: bool) -> Session {
        let set_at = set_at.map(|second| DateTime::UNIX_EPOCH + TimeDelta::seconds(second));
        Session {
            created_pr_urls: vec![format!(
                "https://github.com/example-org/sample/pull/{created}"
            )],
            ..session(
                SessionStatus::Stopped,
                AgentStatus {
                    set_at,
                    ..status(&[2, 4], notified)
                },
            )
        }
    }

    #[tokio::test]
    async fn resumes_the_author_of_a_merge_wait_once_changes_are_requested() {
        let waiting = merge_waiting(4, Some(-1), false);
        let message = indoc! {"
            <armyknife-wait-settled>
            Your wait is over: example-org/sample#2 still pending, example-org/sample#4 changes requested.
            Your note: waiting for the sample
            Some of it will not settle as things stand, so decide how to proceed.
            </armyknife-wait-settled>"};

        assert_eq!(
            run(&waiting, &waiting, false).await,
            Run {
                checked: outcome(Checked::Notified),
                messages: vec![message.to_string()],
                status: merge_waiting(4, Some(-1), true).agent_status.map(|status| {
                    with_observed(status, &[Progress::Pending, Progress::ChangesRequested])
                }),
            },
        );
    }

    #[rstest]
    #[case::anothers_pull_request(merge_waiting(2, Some(-1), false))]
    #[case::requested_before_the_wait(merge_waiting(4, Some(1), false))]
    #[case::unknown_registration(merge_waiting(4, None, false))]
    #[tokio::test]
    async fn keeps_a_merge_wait_despite_requested_changes(#[case] waiting: Session) {
        let urls =
            [2, 4].map(|number| format!("https://github.com/example-org/sample/pull/{number}"));

        assert_eq!(
            run(&waiting, &waiting, false).await,
            Run {
                checked: outcome(Checked::Pending(urls.to_vec())),
                messages: Vec::new(),
                status: waiting
                    .agent_status
                    .clone()
                    .map(|status| with_observed(status, &[Progress::Pending; 2])),
            },
        );
    }

    #[rstest]
    #[case::pending(
        &[1, 2],
        false,
        outcome(Checked::Pending(vec![URL_2.to_string()])),
        &[Progress::Merged, Progress::Pending]
    )]
    #[case::dry_run(&[1], true, outcome(Checked::Notified), &[])]
    #[tokio::test]
    async fn leaves_the_session_alone(
        #[case] targets: &[u64],
        #[case] dry_run: bool,
        #[case] checked: HashMap<String, Checked>,
        #[case] progress: &[Progress],
    ) {
        let waiting = session(SessionStatus::Stopped, status(targets, false));

        assert_eq!(
            run(&waiting, &waiting, dry_run).await,
            Run {
                checked,
                messages: Vec::new(),
                status: Some(with_observed(status(targets, false), progress)),
            },
        );
    }

    #[rstest]
    #[case::running(session(SessionStatus::Running, status(&[1], false)))]
    #[case::ended(session(SessionStatus::Ended, status(&[1], false)))]
    #[case::archived(Session {
        archived_at: Some(Utc::now()),
        ..session(SessionStatus::Paused, status(&[1], false))
    })]
    #[case::already_notified(session(SessionStatus::Stopped, status(&[1], true)))]
    #[tokio::test]
    async fn checks_only_stopped_sessions_that_wait(#[case] waiting: Session) {
        assert_eq!(
            run(&waiting, &waiting, false).await,
            Run {
                checked: HashMap::new(),
                messages: Vec::new(),
                status: waiting.agent_status.clone(),
            },
        );
    }

    #[tokio::test]
    async fn checks_again_when_the_message_cannot_be_saved() {
        let waiting = session(SessionStatus::Stopped, status(&[1], false));

        assert_eq!(
            run_saving(&waiting, &waiting, false, false).await,
            Run {
                checked: outcome(Checked::Pending(Vec::new())),
                messages: Vec::new(),
                status: Some(status(&[1], false)),
            },
        );
    }

    #[tokio::test]
    async fn notifies_despite_observations_saved_during_the_check() {
        let seen = session(SessionStatus::Stopped, status(&[1], false));
        let stored = session(
            SessionStatus::Stopped,
            with_observed(status(&[1], false), &[Progress::Pending]),
        );
        let message = indoc! {"
            <armyknife-wait-settled>
            Your wait is over: example-org/sample#1 merged.
            Your note: waiting for the sample
            Continue the work you were waiting to do.
            </armyknife-wait-settled>"};

        assert_eq!(
            run(&seen, &stored, false).await,
            Run {
                checked: outcome(Checked::Notified),
                messages: vec![message.to_string()],
                status: Some(with_observed(status(&[1], true), &[Progress::Merged])),
            },
        );
    }

    /// `#9` cannot be looked up, so what was last learned of it stays.
    #[rstest]
    #[case::nothing_learned_yet(status(&[9], false))]
    #[case::unchanged(with_observed(status(&[2], false), &[Progress::Pending]))]
    #[case::unreachable(with_observed(status(&[9], false), &[Progress::Pending]))]
    #[tokio::test]
    async fn leaves_the_record_unwritten_when_nothing_new_is_learned(
        #[case] agent_status: AgentStatus,
    ) {
        let dir = TempDir::new().expect("temporary directory should be created");
        let waiting = session(SessionStatus::Stopped, agent_status);
        store::save_session_to(dir.path(), &waiting).expect("session should be saved");
        let revision =
            || store::session_store_revision_from(dir.path()).expect("store revision should load");
        let before = revision();

        check_waits(
            dir.path(),
            std::slice::from_ref(&waiting),
            false,
            &source(),
            |_, _| Ok(()),
        )
        .await;

        assert_eq!(revision(), before);
    }

    #[tokio::test]
    async fn saving_observations_keeps_the_time_of_the_last_update() {
        let dir = TempDir::new().expect("temporary directory should be created");
        let waiting = Session {
            updated_at: DateTime::UNIX_EPOCH,
            ..session(SessionStatus::Stopped, status(&[2], false))
        };
        store::save_session_to(dir.path(), &waiting).expect("session should be saved");

        check_waits(
            dir.path(),
            std::slice::from_ref(&waiting),
            false,
            &source(),
            |_, _| Ok(()),
        )
        .await;

        let stored = store::load_session_from(dir.path(), "fixture")
            .expect("session should load")
            .expect("session should exist");
        assert_eq!(
            (stored.updated_at, stored.agent_status),
            (
                DateTime::UNIX_EPOCH,
                Some(with_observed(status(&[2], false), &[Progress::Pending])),
            ),
        );
    }

    #[tokio::test]
    async fn keeps_a_status_set_during_the_check() {
        let seen = session(SessionStatus::Stopped, status(&[1], false));
        let stored = session(SessionStatus::Stopped, status(&[2], false));

        assert_eq!(
            run(&seen, &stored, false).await,
            Run {
                checked: outcome(Checked::NotWaiting),
                messages: Vec::new(),
                status: Some(status(&[2], false)),
            },
        );
    }
}
