use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::future::join_all;
use serde::Serialize;

use crate::commands::agent::types::Session;
use crate::infra::git::cmd::run_git;
use crate::infra::git::get_default_branch_for_repo;
use crate::infra::process::ProcessInPath;
use crate::infra::process::find_non_shell_processes_in_path;
use crate::shared::cleanup::{self, WorktreeProcessGuardError};
use crate::shared::worktree;
use crate::shared::worktree_delete::discard::{self, CommitInspection};
use crate::shared::worktree_delete::{self, MergeGuardStatus, WorktreeDeleteTarget};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CloseChecks {
    path: String,
    files: Vec<String>,
    changes: Vec<CloseChange>,
    commits: Vec<CloseCommit>,
    commit_inspection_unavailable: bool,
    branch: Option<String>,
    merged: Option<bool>,
    reason: Option<String>,
    processes: Vec<CloseProcess>,
    process_inspection_unavailable: bool,
    worktrees: Vec<CloseDiscardWorktree>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CloseDiscardWorktree {
    session_id: String,
    path: String,
    changes: Vec<CloseChange>,
    commits: Vec<CloseCommit>,
    commit_inspection_unavailable: bool,
    branch: Option<String>,
}

impl CloseDiscardWorktree {
    fn from_checks(session_id: String, checks: &CloseChecks) -> Self {
        Self {
            session_id,
            path: checks.path.clone(),
            changes: checks.changes.clone(),
            commits: checks.commits.clone(),
            commit_inspection_unavailable: checks.commit_inspection_unavailable,
            branch: checks.branch.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
struct CloseChange {
    status: String,
    path: String,
}

pub(super) use discard::CloseCommit;

#[derive(Debug, Serialize)]
struct CloseProcess {
    pid: u32,
    name: String,
}

async fn inspect_close_merge_status(
    branch: String,
    status: impl Future<Output = crate::infra::git::MergeStatus>,
) -> Option<MergeGuardStatus> {
    tokio::time::timeout(Duration::from_secs(5), status)
        .await
        .ok()
        .map(|status| worktree_delete::classify_merge_guard_status(branch, status))
}

impl CloseChecks {
    pub(super) async fn inspect(
        session: &Session,
        descendants: &[Session],
        filter_stopped_agent: bool,
        keep_worktree: bool,
    ) -> Self {
        let (mut checks, target_worktree) =
            Self::inspect_single(session, filter_stopped_agent).await;
        let inspected_descendants = join_all(
            descendants
                .iter()
                .map(|descendant| Self::inspect_discard_worktree(descendant)),
        )
        .await;
        let mut worktrees = Vec::with_capacity(descendants.len() + 1);
        if !keep_worktree {
            worktrees.extend(target_worktree);
        }
        worktrees.extend(inspected_descendants.into_iter().flatten());
        checks.worktrees = worktrees;
        checks
    }

    async fn inspect_single(
        session: &Session,
        filter_stopped_agent: bool,
    ) -> (Self, Option<CloseDiscardWorktree>) {
        let session_path = session.cwd.clone();
        let target_path = session_path.clone();
        let target = match tokio::task::spawn_blocking(move || {
            worktree_delete::resolve_target(&target_path)
        })
        .await
        {
            Ok(Ok(target)) => Some(target),
            Ok(Err(error)) => {
                tracing::warn!(
                    event = "agent.watch_web.close_checks_target_resolution_failed",
                    session = %session.session_id,
                    path = %session_path.display(),
                    error = %error,
                );
                None
            }
            Err(error) => {
                tracing::warn!(
                    event = "agent.watch_web.close_checks_target_resolution_failed",
                    session = %session.session_id,
                    path = %session_path.display(),
                    error = %error,
                );
                None
            }
        };
        match target {
            Some(target) => {
                let is_linked_worktree = target.worktree_path != target.main_repo.workdir();
                let branch = worktree_delete::resolve_merge_guard_branch(
                    &target.main_repo,
                    target.branch_name.as_deref(),
                );
                let process_session = session.clone();
                let checks = Self::inspect_target(target, branch, move |path| {
                    check_process_guard_for_close(
                        path,
                        &process_session,
                        filter_stopped_agent,
                        |session| {
                            crate::commands::agent::close::resolve_agent_pid_for_session(session)
                                .ok()
                                .flatten()
                        },
                        find_non_shell_processes_in_path,
                    )
                })
                .await;
                let worktree = is_linked_worktree.then(|| {
                    CloseDiscardWorktree::from_checks(session.session_id.clone(), &checks)
                });
                (checks, worktree)
            }
            None => (
                Self::inspect_without_target(session_path, session.clone(), filter_stopped_agent)
                    .await,
                None,
            ),
        }
    }

    async fn inspect_discard_worktree(session: &Session) -> Option<CloseDiscardWorktree> {
        let session_path = session.cwd.clone();
        let target = match tokio::task::spawn_blocking(move || {
            worktree_delete::resolve_target(&session_path)
        })
        .await
        {
            Ok(Ok(target)) => target,
            Ok(Err(error)) => {
                tracing::warn!(
                    event = "agent.watch_web.close_checks_target_resolution_failed",
                    session = %session.session_id,
                    path = %session.cwd.display(),
                    error = %error,
                );
                return None;
            }
            Err(error) => {
                tracing::warn!(
                    event = "agent.watch_web.close_checks_target_resolution_failed",
                    session = %session.session_id,
                    path = %session.cwd.display(),
                    error = %error,
                );
                return None;
            }
        };
        if target.worktree_path == target.main_repo.workdir() {
            return None;
        }
        let branch = worktree_delete::resolve_merge_guard_branch(
            &target.main_repo,
            target.branch_name.as_deref(),
        );
        let checks = Self::inspect_target(target, branch, |_| Ok(Vec::new())).await;
        Some(CloseDiscardWorktree::from_checks(
            session.session_id.clone(),
            &checks,
        ))
    }

    async fn inspect_target<Processes>(
        target: WorktreeDeleteTarget,
        branch: Option<String>,
        inspect_process_guard: Processes,
    ) -> Self
    where
        Processes:
            FnOnce(&Path) -> Result<Vec<ProcessInPath>, WorktreeProcessGuardError> + Send + 'static,
    {
        let worktree_path = target.worktree_path.clone();
        let repo = target.main_repo;
        let merge_repo = repo.clone();
        let commits_repo = repo.clone();
        Self::inspect_with(
            worktree_path,
            branch,
            true,
            |path| worktree::uncommitted_changes(path).unwrap_or_default(),
            move |branch| async move {
                // The preview checks local refs; close fetches and revalidates before deletion.
                let status_branch = branch.clone();
                inspect_close_merge_status(branch, async move {
                    worktree_delete::get_merge_status_for_branch_from_local_refs(
                        &merge_repo,
                        &status_branch,
                    )
                    .await
                })
                .await
            },
            move |branch| {
                discard::read_branch_commits(
                    commits_repo.workdir(),
                    &branch,
                    || get_default_branch_for_repo(&commits_repo).ok(),
                    |path, args| run_git(path, args).ok(),
                )
            },
            inspect_process_guard,
        )
        .await
    }

    async fn inspect_without_target(
        worktree_path: PathBuf,
        session: Session,
        filter_stopped_agent: bool,
    ) -> Self {
        let process_session = session;
        Self::inspect_with(
            worktree_path,
            None,
            false,
            |path| worktree::uncommitted_changes(path).unwrap_or_default(),
            |_| async { None },
            |_| CommitInspection {
                commits: Vec::new(),
                unavailable: false,
            },
            move |path| {
                check_process_guard_for_close(
                    path,
                    &process_session,
                    filter_stopped_agent,
                    |session| {
                        crate::commands::agent::close::resolve_agent_pid_for_session(session)
                            .ok()
                            .flatten()
                    },
                    find_non_shell_processes_in_path,
                )
            },
        )
        .await
    }

    async fn inspect_with<Changes, Merge, MergeFuture, Commits, Processes>(
        worktree_path: PathBuf,
        branch: Option<String>,
        commit_inspection_required: bool,
        inspect_changes: Changes,
        inspect_merge_status: Merge,
        inspect_commits: Commits,
        inspect_process_guard: Processes,
    ) -> Self
    where
        Changes: FnOnce(&Path) -> Vec<worktree::UncommittedChange> + Send + 'static,
        Merge: FnOnce(String) -> MergeFuture,
        MergeFuture: Future<Output = Option<MergeGuardStatus>>,
        Commits: FnOnce(String) -> CommitInspection + Send + 'static,
        Processes:
            FnOnce(&Path) -> Result<Vec<ProcessInPath>, WorktreeProcessGuardError> + Send + 'static,
    {
        let inspection_path = worktree_path.clone();
        let files_and_processes = tokio::task::spawn_blocking(move || {
            let changes = inspect_changes(&inspection_path);
            let processes = inspect_process_guard(&inspection_path);
            (changes, processes)
        });
        let merge_status = match branch.clone() {
            Some(branch) => inspect_merge_status(branch).await,
            None => None,
        };
        let commit_inspection = match merge_status.as_ref() {
            Some(status) => match &status.status {
                crate::infra::git::MergeStatus::NotMerged { .. }
                | crate::infra::git::MergeStatus::Closed { .. } => {
                    let branch = status.branch.clone();
                    tokio::task::spawn_blocking(move || inspect_commits(branch))
                        .await
                        .unwrap_or(CommitInspection {
                            commits: Vec::new(),
                            unavailable: true,
                        })
                }
                crate::infra::git::MergeStatus::Merged { .. }
                | crate::infra::git::MergeStatus::NoUniqueCommits { .. } => CommitInspection {
                    commits: Vec::new(),
                    unavailable: false,
                },
            },
            None if branch.is_some() => CommitInspection {
                commits: Vec::new(),
                unavailable: true,
            },
            None => CommitInspection {
                commits: Vec::new(),
                unavailable: commit_inspection_required,
            },
        };
        let (changes, processes) = files_and_processes
            .await
            .map(|(changes, processes)| (changes, Some(processes)))
            .unwrap_or_default();

        Self::from_observations(
            worktree_path,
            changes,
            commit_inspection.commits,
            commit_inspection.unavailable,
            branch,
            merge_status,
            processes,
        )
    }

    pub(super) fn from_observations(
        worktree_path: PathBuf,
        changes: Vec<worktree::UncommittedChange>,
        commits: Vec<CloseCommit>,
        commit_inspection_unavailable: bool,
        branch: Option<String>,
        merge_status: Option<MergeGuardStatus>,
        process_inspection: Option<Result<Vec<ProcessInPath>, WorktreeProcessGuardError>>,
    ) -> Self {
        let (branch, merged, reason) = match merge_status {
            Some(status) => {
                let merged = matches!(
                    &status.status,
                    crate::infra::git::MergeStatus::Merged { .. }
                        | crate::infra::git::MergeStatus::NoUniqueCommits { .. }
                );
                let reason = (!merged).then(|| status.status.reason().to_string());
                (Some(status.branch), Some(merged), reason)
            }
            None => (branch, None, None),
        };
        let (processes, process_inspection_unavailable) = match process_inspection {
            Some(Ok(processes)) => (processes, false),
            Some(Err(WorktreeProcessGuardError::ActiveProcesses { processes, .. })) => {
                (processes, false)
            }
            Some(Err(WorktreeProcessGuardError::InspectionUnavailable { .. })) | None => {
                (Vec::new(), true)
            }
        };
        let processes = processes
            .into_iter()
            .map(|process| CloseProcess {
                pid: process.pid,
                name: process.comm,
            })
            .collect();
        let files = changes.iter().map(|change| change.path.clone()).collect();
        let changes = changes
            .into_iter()
            .map(|change| CloseChange {
                status: change.status,
                path: change.path,
            })
            .collect();

        Self {
            path: worktree_path.display().to_string(),
            files,
            changes,
            commits,
            commit_inspection_unavailable,
            branch,
            merged,
            reason,
            processes,
            process_inspection_unavailable,
            worktrees: Vec::new(),
        }
    }
}

pub(super) fn check_process_guard_for_close(
    worktree_path: &Path,
    session: &Session,
    filter_stopped_agent: bool,
    resolve_agent_pid: impl FnOnce(&Session) -> Option<u32>,
    detect_processes: impl FnOnce(&Path) -> Option<Vec<ProcessInPath>>,
) -> Result<Vec<ProcessInPath>, WorktreeProcessGuardError> {
    let stopped_agent_pid = filter_stopped_agent
        .then(|| resolve_agent_pid(session))
        .flatten();
    cleanup::check_process_guard(worktree_path, false, |path| {
        detect_processes(path).map(|processes| {
            processes
                .into_iter()
                .filter(|process| Some(process.pid) != stopped_agent_pid)
                .collect()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::git::MergeStatus;
    use serde_json::json;

    #[test]
    fn serializes_all_close_guard_observations() {
        let checks = CloseChecks::from_observations(
            PathBuf::from("/fictional/worktree"),
            vec![change("M", "src/fictional.rs")],
            vec![commit(
                "1111111111111111111111111111111111111111",
                "preserve fictional work",
            )],
            false,
            Some("feature/fictional".to_string()),
            Some(worktree_delete::classify_merge_guard_status(
                "feature/fictional".to_string(),
                MergeStatus::NotMerged {
                    reason: "pull request is open".to_string(),
                },
            )),
            Some(Err(WorktreeProcessGuardError::ActiveProcesses {
                worktree_path: PathBuf::from("/fictional/worktree"),
                process_list: "12345 (fictional-worker)".to_string(),
                processes: vec![ProcessInPath {
                    pid: 12345,
                    comm: "fictional-worker".to_string(),
                }],
            })),
        );

        assert_eq!(
            serde_json::to_value(checks).unwrap(),
            json!({
                "path": "/fictional/worktree",
                "files": ["src/fictional.rs"],
                "changes": [{ "status": "M", "path": "src/fictional.rs" }],
                "commits": [{
                    "sha": "1111111111111111111111111111111111111111",
                    "subject": "preserve fictional work",
                }],
                "commitInspectionUnavailable": false,
                "branch": "feature/fictional",
                "merged": false,
                "reason": "pull request is open",
                "processes": [{ "pid": 12345, "name": "fictional-worker" }],
                "processInspectionUnavailable": false,
                "worktrees": [],
            }),
        );
    }

    #[test]
    fn serializes_descendant_worktrees_for_discard_confirmation() {
        let mut checks = CloseChecks::from_observations(
            PathBuf::from("/fictional/main-checkout"),
            Vec::new(),
            Vec::new(),
            false,
            Some("main".to_string()),
            None,
            Some(Ok(Vec::new())),
        );
        checks.worktrees.push(CloseDiscardWorktree {
            session_id: "fictional-child-session".to_string(),
            path: "/fictional/child-worktree".to_string(),
            changes: vec![CloseChange {
                status: "M".to_string(),
                path: "src/fictional_child.rs".to_string(),
            }],
            commits: vec![commit(
                "1111111111111111111111111111111111111111",
                "preserve fictional child work",
            )],
            commit_inspection_unavailable: false,
            branch: Some("feature/fictional-child".to_string()),
        });

        assert_eq!(
            serde_json::to_value(checks).unwrap(),
            json!({
                "path": "/fictional/main-checkout",
                "files": [],
                "changes": [],
                "commits": [],
                "commitInspectionUnavailable": false,
                "branch": "main",
                "merged": null,
                "reason": null,
                "processes": [],
                "processInspectionUnavailable": false,
                "worktrees": [{
                    "sessionId": "fictional-child-session",
                    "path": "/fictional/child-worktree",
                    "changes": [{ "status": "M", "path": "src/fictional_child.rs" }],
                    "commits": [{
                        "sha": "1111111111111111111111111111111111111111",
                        "subject": "preserve fictional child work",
                    }],
                    "commitInspectionUnavailable": false,
                    "branch": "feature/fictional-child",
                }],
            }),
        );
    }

    #[rstest::rstest]
    #[case::merged(MergeStatus::Merged { reason: "fictional change merged".to_string() }, true, None)]
    #[case::closed(MergeStatus::Closed { reason: "fictional change closed".to_string() }, false, Some("fictional change closed"))]
    #[case::no_unique_commits(MergeStatus::NoUniqueCommits { reason: "fictional commits are already included".to_string() }, true, None)]
    #[case::not_merged(MergeStatus::NotMerged { reason: "fictional change is open".to_string() }, false, Some("fictional change is open"))]
    fn merged_reflects_whether_the_branch_has_unique_commits(
        #[case] status: MergeStatus,
        #[case] expected_merged: bool,
        #[case] expected_reason: Option<&str>,
    ) {
        let checks = CloseChecks::from_observations(
            PathBuf::from("/fictional/worktree"),
            Vec::new(),
            Vec::new(),
            false,
            Some("feature/fictional".to_string()),
            Some(worktree_delete::classify_merge_guard_status(
                "feature/fictional".to_string(),
                status,
            )),
            Some(Ok(Vec::new())),
        );

        assert_eq!(
            serde_json::to_value(checks).unwrap(),
            json!({
                "path": "/fictional/worktree",
                "files": [],
                "changes": [],
                "commits": [],
                "commitInspectionUnavailable": false,
                "branch": "feature/fictional",
                "merged": expected_merged,
                "reason": expected_reason,
                "processes": [],
                "processInspectionUnavailable": false,
                "worktrees": [],
            }),
        );
    }

    #[tokio::test]
    async fn no_unique_commits_are_cleanup_eligible_in_watch_close_check() {
        let checks = CloseChecks::inspect_with(
            PathBuf::from("/fictional/worktree"),
            Some("feature/fictional".to_string()),
            true,
            |_| Vec::new(),
            |branch| async move {
                inspect_close_merge_status(branch, async {
                    MergeStatus::NoUniqueCommits {
                        reason: "No commits unique to branch".to_string(),
                    }
                })
                .await
            },
            |_| CommitInspection {
                commits: vec![commit(
                    "1111111111111111111111111111111111111111",
                    "must not be listed",
                )],
                unavailable: false,
            },
            |_| Ok(Vec::new()),
        )
        .await;

        assert_eq!(
            serde_json::to_value(checks).unwrap(),
            json!({
                "path": "/fictional/worktree",
                "files": [],
                "changes": [],
                "commits": [],
                "commitInspectionUnavailable": false,
                "branch": "feature/fictional",
                "merged": true,
                "reason": null,
                "processes": [],
                "processInspectionUnavailable": false,
                "worktrees": [],
            }),
        );
    }

    #[tokio::test]
    async fn closed_unmerged_branch_commits_are_included_in_close_checks() {
        let checks = CloseChecks::inspect_with(
            PathBuf::from("/fictional/worktree"),
            Some("feature/fictional".to_string()),
            true,
            |_| Vec::new(),
            |branch| async move {
                inspect_close_merge_status(branch, async {
                    MergeStatus::Closed {
                        reason: "pull request is closed without merging".to_string(),
                    }
                })
                .await
            },
            |_| CommitInspection {
                commits: vec![commit(
                    "1111111111111111111111111111111111111111",
                    "preserve fictional work",
                )],
                unavailable: false,
            },
            |_| Ok(Vec::new()),
        )
        .await;

        assert_eq!(
            serde_json::to_value(checks).unwrap(),
            json!({
                "path": "/fictional/worktree",
                "files": [],
                "changes": [],
                "commits": [{
                    "sha": "1111111111111111111111111111111111111111",
                    "subject": "preserve fictional work",
                }],
                "commitInspectionUnavailable": false,
                "branch": "feature/fictional",
                "merged": false,
                "reason": "pull request is closed without merging",
                "processes": [],
                "processInspectionUnavailable": false,
                "worktrees": [],
            }),
        );
    }

    #[test]
    fn missing_observations_use_the_documented_null_and_empty_values() {
        let checks = CloseChecks::from_observations(
            PathBuf::from("/fictional/detached-worktree"),
            Vec::new(),
            Vec::new(),
            false,
            None,
            None,
            Some(Err(WorktreeProcessGuardError::InspectionUnavailable {
                worktree_path: PathBuf::from("/fictional/detached-worktree"),
            })),
        );

        assert_eq!(
            serde_json::to_value(checks).unwrap(),
            json!({
                "path": "/fictional/detached-worktree",
                "files": [],
                "changes": [],
                "commits": [],
                "commitInspectionUnavailable": false,
                "branch": null,
                "merged": null,
                "reason": null,
                "processes": [],
                "processInspectionUnavailable": true,
                "worktrees": [],
            }),
        );
    }

    #[test]
    fn unavailable_merge_status_keeps_the_known_branch_without_a_reason() {
        let checks = CloseChecks::from_observations(
            PathBuf::from("/fictional/worktree"),
            Vec::new(),
            Vec::new(),
            true,
            Some("feature/fictional".to_string()),
            None,
            Some(Ok(Vec::new())),
        );

        assert_eq!(
            serde_json::to_value(checks).unwrap(),
            json!({
                "path": "/fictional/worktree",
                "files": [],
                "changes": [],
                "commits": [],
                "commitInspectionUnavailable": true,
                "branch": "feature/fictional",
                "merged": null,
                "reason": null,
                "processes": [],
                "processInspectionUnavailable": false,
                "worktrees": [],
            }),
        );
    }

    #[tokio::test]
    async fn missing_merge_status_marks_commit_inspection_unavailable() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let commits_checked = Arc::new(AtomicBool::new(false));
        let commits_flag = Arc::clone(&commits_checked);
        let checks = CloseChecks::inspect_with(
            PathBuf::from("/fictional/worktree"),
            Some("feature/fictional".to_string()),
            true,
            |_| Vec::new(),
            |_| async { None },
            move |_| {
                commits_flag.store(true, Ordering::SeqCst);
                CommitInspection {
                    commits: Vec::new(),
                    unavailable: false,
                }
            },
            |_| Ok(Vec::new()),
        )
        .await;

        assert_eq!(
            (
                commits_checked.load(Ordering::SeqCst),
                serde_json::to_value(checks).unwrap(),
            ),
            (
                false,
                json!({
                    "path": "/fictional/worktree",
                    "files": [],
                    "changes": [],
                    "commits": [],
                    "commitInspectionUnavailable": true,
                    "branch": "feature/fictional",
                    "merged": null,
                    "reason": null,
                    "processes": [],
                    "processInspectionUnavailable": false,
                    "worktrees": [],
                }),
            ),
        );
    }

    fn fictional_session() -> Session {
        serde_json::from_value(json!({
            "session_id": "fictional-session",
            "cwd": "/fictional/worktree",
            "tmux_info": {
                "session_name": "fictional-session",
                "window_name": "fictional-window",
                "window_index": 0,
                "pane_id": "%12",
                "socket_path": "/fictional/tmux.sock",
            },
            "status": "running",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_message": null,
        }))
        .unwrap()
    }

    #[rstest::rstest]
    #[case::stopped_agent_is_filtered(
        true,
        "23456 (fictional-worker)",
        vec![(23456, "fictional-worker")],
    )]
    #[case::running_agent_remains_a_blocker(
        false,
        "12345 (fictional-agent), 23456 (fictional-worker)",
        vec![(12345, "fictional-agent"), (23456, "fictional-worker")],
    )]
    fn process_guard_filters_only_the_agent_selected_for_stopping(
        #[case] filter_stopped_agent: bool,
        #[case] expected_process_list: &str,
        #[case] expected_processes: Vec<(u32, &str)>,
    ) {
        let worktree_path = PathBuf::from("/fictional/worktree");
        let session = fictional_session();
        let actual = check_process_guard_for_close(
            &worktree_path,
            &session,
            filter_stopped_agent,
            |session| (session.session_id == "fictional-session").then_some(12345),
            |_| {
                Some(vec![
                    ProcessInPath {
                        pid: 12345,
                        comm: "fictional-agent".to_string(),
                    },
                    ProcessInPath {
                        pid: 23456,
                        comm: "fictional-worker".to_string(),
                    },
                ])
            },
        );
        let Err(WorktreeProcessGuardError::ActiveProcesses {
            worktree_path,
            process_list,
            processes,
        }) = actual
        else {
            panic!("expected active process guard error");
        };

        assert_eq!(
            (
                worktree_path.display().to_string(),
                process_list,
                processes
                    .into_iter()
                    .map(|process| (process.pid, process.comm))
                    .collect::<Vec<_>>(),
            ),
            (
                "/fictional/worktree".to_string(),
                expected_process_list.to_string(),
                expected_processes
                    .into_iter()
                    .map(|(pid, comm)| (pid, comm.to_string()))
                    .collect::<Vec<_>>(),
            ),
        );
    }

    #[tokio::test]
    async fn inspect_runs_each_guard_check_before_building_the_payload() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let files_checked = Arc::new(AtomicBool::new(false));
        let branch_checked = Arc::new(AtomicBool::new(false));
        let processes_checked = Arc::new(AtomicBool::new(false));
        let files_flag = Arc::clone(&files_checked);
        let branch_flag = Arc::clone(&branch_checked);
        let processes_flag = Arc::clone(&processes_checked);
        let checks = CloseChecks::inspect_with(
            PathBuf::from("/fictional/worktree"),
            Some("feature/fictional".to_string()),
            true,
            move |_| {
                files_flag.store(true, Ordering::SeqCst);
                vec![change("M", "src/fictional.rs")]
            },
            move |branch| {
                branch_flag.store(true, Ordering::SeqCst);
                async move {
                    Some(worktree_delete::classify_merge_guard_status(
                        branch,
                        MergeStatus::NotMerged {
                            reason: "pull request is open".to_string(),
                        },
                    ))
                }
            },
            |_| CommitInspection {
                commits: vec![commit(
                    "1111111111111111111111111111111111111111",
                    "preserve fictional work",
                )],
                unavailable: false,
            },
            move |path| {
                processes_flag.store(true, Ordering::SeqCst);
                Err(WorktreeProcessGuardError::ActiveProcesses {
                    worktree_path: path.to_path_buf(),
                    process_list: "12345 (fictional-worker)".to_string(),
                    processes: vec![ProcessInPath {
                        pid: 12345,
                        comm: "fictional-worker".to_string(),
                    }],
                })
            },
        )
        .await;

        assert_eq!(
            (
                files_checked.load(Ordering::SeqCst),
                branch_checked.load(Ordering::SeqCst),
                processes_checked.load(Ordering::SeqCst),
                serde_json::to_value(checks).unwrap(),
            ),
            (
                true,
                true,
                true,
                json!({
                    "path": "/fictional/worktree",
                    "files": ["src/fictional.rs"],
                    "changes": [{ "status": "M", "path": "src/fictional.rs" }],
                    "commits": [{
                        "sha": "1111111111111111111111111111111111111111",
                        "subject": "preserve fictional work",
                    }],
                    "commitInspectionUnavailable": false,
                    "branch": "feature/fictional",
                    "merged": false,
                    "reason": "pull request is open",
                    "processes": [{ "pid": 12345, "name": "fictional-worker" }],
                    "processInspectionUnavailable": false,
                    "worktrees": [],
                }),
            ),
        );
    }

    #[rstest::rstest]
    #[case::worktree_without_local_branch(true, true)]
    #[case::session_without_worktree(false, false)]
    #[tokio::test]
    async fn missing_branch_is_unavailable_only_for_a_worktree_target(
        #[case] commit_inspection_required: bool,
        #[case] expected_unavailable: bool,
    ) {
        let checks = CloseChecks::inspect_with(
            PathBuf::from("/fictional/worktree"),
            None,
            commit_inspection_required,
            |_| Vec::new(),
            |_| async { None },
            |_| CommitInspection {
                commits: Vec::new(),
                unavailable: false,
            },
            |_| Ok(Vec::new()),
        )
        .await;

        assert_eq!(
            serde_json::to_value(checks).unwrap(),
            json!({
                "path": "/fictional/worktree",
                "files": [],
                "changes": [],
                "commits": [],
                "commitInspectionUnavailable": expected_unavailable,
                "branch": null,
                "merged": null,
                "reason": null,
                "processes": [],
                "processInspectionUnavailable": false,
                "worktrees": [],
            }),
        );
    }

    fn change(status: &str, path: &str) -> worktree::UncommittedChange {
        worktree::UncommittedChange {
            status: status.to_string(),
            path: path.to_string(),
        }
    }

    fn commit(sha: &str, subject: &str) -> CloseCommit {
        CloseCommit {
            sha: sha.to_string(),
            subject: subject.to_string(),
        }
    }
}
