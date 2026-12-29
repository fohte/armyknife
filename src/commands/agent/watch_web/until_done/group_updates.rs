use std::collections::HashSet;
use std::path::Path;

use tokio::sync::OwnedMutexGuard;

use crate::commands::agent::store;
use crate::commands::agent::watch_web::actions;

pub(super) struct RelatedSessionUpdates<'a> {
    pub(super) sessions_dir: &'a Path,
    pub(super) task_id: &'a str,
    pub(super) primary_session_id: &'a str,
    pub(super) same_task_sessions: &'a [String],
    pub(super) waits: &'a [store::WatchWebUntilDoneWait],
    pub(super) result: &'a store::WatchWebUntilDoneResult,
    pub(super) failed: bool,
}

pub(super) async fn update_related_sessions(
    updates: RelatedSessionUpdates<'_>,
    session_action_guards: &mut Vec<OwnedMutexGuard<()>>,
    session_action_locks: &actions::SessionActionLocks,
) {
    let waiting_session_ids = updates
        .waits
        .iter()
        .filter(|wait| wait.task_id == updates.task_id)
        .map(|wait| wait.session_id.as_str())
        .collect::<HashSet<_>>();
    for session_id in updates.same_task_sessions.iter().filter(|session_id| {
        *session_id != updates.primary_session_id
            && (updates.failed || !waiting_session_ids.contains(session_id.as_str()))
    }) {
        if !updates.failed {
            session_action_guards
                .push(actions::lock_session_action(session_action_locks, session_id).await);
        }
        let sessions_dir = updates.sessions_dir.to_owned();
        let id = session_id.clone();
        let task_id = updates.task_id.to_owned();
        let expected_wait_targets = updates
            .waits
            .iter()
            .find(|wait| wait.session_id == id && wait.task_id == task_id)
            .map(|wait| wait.targets.clone());
        let needs_action = updates.failed || id != updates.primary_session_id;
        let session_result = updates.failed.then(|| updates.result.clone());
        let update_result = tokio::task::spawn_blocking(move || {
            store::finish_watch_web_until_done_from(
                &sessions_dir,
                &id,
                &task_id,
                expected_wait_targets.as_deref(),
                session_result.as_ref(),
                needs_action,
            )
        })
        .await;
        match update_result {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => {
                tracing::warn!(%error, session_id = %session_id, "failed to update until-done session action state")
            }
            Err(error) => {
                tracing::warn!(%error, session_id = %session_id, "failed to join until-done session action state update")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;

    use chrono::{TimeZone, Utc};
    use tempfile::TempDir;

    use super::*;
    use crate::commands::agent::types::{Engine, Session, SessionStatus};

    fn session(session_id: &str) -> Session {
        Session {
            launch_id: None,
            session_id: session_id.to_owned(),
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: BTreeSet::new(),
            web_uis: Vec::new(),
            pending_human_review_ids: BTreeSet::new(),
            cwd: PathBuf::from("/workspace/example"),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status: SessionStatus::Stopped,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: Utc.timestamp_opt(1_234_567, 0).unwrap(),
            updated_at: Utc.timestamp_opt(1_234_567, 0).unwrap(),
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
            pending_permission_request_ids: BTreeMap::new(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            engine: Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    #[tokio::test]
    async fn failed_wait_marks_every_session_for_the_task_as_needs_action() {
        let sessions_dir = TempDir::new().expect("sessions directory should be created");
        let task_id = "task-fixture";
        let targets = vec!["https://github.com/sample-org/sample-repo/pull/23".to_owned()];
        let session_ids = vec!["sample-session-a".to_owned(), "sample-session-b".to_owned()];
        let occurred_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let result = store::WatchWebUntilDoneResult {
            outcome: store::WatchWebUntilDoneOutcome::Failed,
            task_id: task_id.to_owned(),
            targets: vec![store::WatchWebUntilDoneTarget {
                id: "https://github.com/sample-org/sample-repo/pull/23".to_owned(),
                kind: "github_pull_request".to_owned(),
                reference: "https://github.com/sample-org/sample-repo/pull/23".to_owned(),
                title: "Sample pull request".to_owned(),
                url: Some("https://github.com/sample-org/sample-repo/pull/23".to_owned()),
                state: "failed".to_owned(),
                condition: None,
            }],
            occurred_at,
            reason: Some(
                "Waiting target failure: Sample pull request was closed without merging".to_owned(),
            ),
        };
        let waits = session_ids
            .iter()
            .map(|session_id| store::WatchWebUntilDoneWait {
                session_id: session_id.clone(),
                task_id: task_id.to_owned(),
                targets: targets.clone(),
                registered_at: None,
            })
            .collect::<Vec<_>>();
        for session_id in &session_ids {
            let session = session(session_id);
            store::save_session_to(sessions_dir.path(), &session).expect("session should save");
            store::set_watch_web_later_after_until_done_in(
                sessions_dir.path(),
                session_id,
                task_id,
                &targets,
                session.updated_at,
                session.updated_at,
            )
            .expect("wait should save");
        }
        store::finish_watch_web_until_done_from(
            sessions_dir.path(),
            &session_ids[0],
            task_id,
            Some(&targets),
            Some(&result),
            true,
        )
        .expect("primary session failure should save");

        let session_action_locks = actions::SessionActionLocks::default();
        update_related_sessions(
            RelatedSessionUpdates {
                sessions_dir: sessions_dir.path(),
                task_id,
                primary_session_id: &session_ids[0],
                same_task_sessions: &session_ids,
                waits: &waits,
                result: &result,
                failed: true,
            },
            &mut Vec::new(),
            &session_action_locks,
        )
        .await;

        assert_eq!(
            (
                store::watch_web_until_done_results_from(sessions_dir.path(), &session_ids)
                    .expect("failure results should load"),
                store::WatchWebReadStore::open(sessions_dir.path())
                    .watch_web_until_done_needs_action(&session_ids)
                    .expect("needs-action sessions should load"),
            ),
            (
                vec![
                    (session_ids[0].clone(), result.clone()),
                    (session_ids[1].clone(), result),
                ],
                session_ids,
            ),
        );
    }
}
