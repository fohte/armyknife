//! Notifies a delegator session when a delegated worktree's branch PR has
//! merged, so a delegator blocked on "wait for this PR to merge" can
//! continue.
//!
//! Shared by all three worktree-cleanup entry points (`agent close`, `agent
//! clean`, and the TUI clean view's detached `agent internal clean-detached` child) so
//! the notification fires identically regardless of which one removes a
//! merged worktree.

use std::collections::HashSet;
use std::future::Future;
use std::path::Path;

use crate::commands::agent::peer::notify::notify as notify_peer_session;
use crate::commands::agent::store;
use crate::infra::git::{GitRepo, github_owner_and_repo};
use crate::infra::github::{GitHubClient, PrClient};
use crate::shared::config::load_config_or_default;
use crate::shared::sanitize::strip_angle_brackets;

/// Tracing target for failures on this path. The TUI clean view's detached
/// child has its stderr wired to `/dev/null`, so the rotating log is the
/// only channel that reaches it; interactive callers (`agent close`, `agent
/// clean`) additionally get the same message on stderr.
const EVENT_TARGET: &str = "armyknife::shared::merge_notify";

/// Notifies the delegator of this worktree's delegate session that the
/// branch's PR has merged. Does not verify merge status itself -- callers
/// must confirm the branch is merged (e.g. via `MergeStatus::is_merged`)
/// before calling, or the notification will misreport whatever PR state is
/// found. No-op if no delegate session is tracked for this worktree.
/// Otherwise best-effort: any failure (delegator already `Ended`, no PR URL
/// resolvable, socket unreachable) is reported via [`warn_notify_failure`]
/// and swallowed -- notification is a courtesy, never a precondition for
/// worktree deletion to succeed. If `agent.merge_notification` is unset, the
/// notification is skipped and the reason is recorded in the tracing log.
pub async fn notify_delegator_of_merge(main_repo: &GitRepo, branch: &str, worktree_path: &Path) {
    let delegates = find_delegate_sessions(worktree_path);
    if delegates.is_empty() {
        return;
    }

    let config = load_config_or_default();
    notify_delegators(
        delegates,
        config.agent.merge_notification.as_deref(),
        branch,
        || fetch_merged_pr_url(main_repo, branch),
        |delegator_id, message| notify_peer_session(delegator_id, message, None, None).map(|_| ()),
    )
    .await;
}

pub(crate) async fn notify_delegators<Fetch, FetchFuture, Notify>(
    delegates: Vec<String>,
    template: Option<&str>,
    branch: &str,
    fetch_pr_url: Fetch,
    mut notify: Notify,
) where
    Fetch: FnOnce() -> FetchFuture,
    FetchFuture: Future<Output = anyhow::Result<Option<String>>>,
    Notify: FnMut(&str, &str) -> anyhow::Result<()>,
{
    let Some(template) = template else {
        tracing::info!(
            target: EVENT_TARGET,
            event = "merge_notify.skipped",
            reason = "template_unset",
            "Skipping merge notification because agent.merge_notification is not configured"
        );
        return;
    };

    let pr_url = match fetch_pr_url().await {
        Ok(Some(url)) => url,
        Ok(None) => {
            warn_notify_failure(&format!(
                "no PR found for branch '{branch}'; skipping merge notification"
            ));
            return;
        }
        Err(e) => {
            warn_notify_failure(&format!(
                "failed to fetch PR info for branch '{branch}': {e}; skipping merge notification"
            ));
            return;
        }
    };

    let message = build_merge_notification(template, branch, &pr_url);

    for delegator_id in delegates {
        if let Err(e) = notify(&delegator_id, &message) {
            warn_notify_failure(&format!(
                "failed to notify delegator session {delegator_id}: {e}"
            ));
        }
    }
}

/// Emits a warning both to stderr (visible for interactive `agent close` / `wm
/// clean`) and to the shared tracing log (the only channel that reaches the
/// TUI clean view's detached child).
fn warn_notify_failure(msg: &str) {
    eprintln!("Warning: {msg}");
    tracing::warn!(target: EVENT_TARGET, event = "merge_notify.err", msg);
}

/// Delegator session IDs for delegate sessions whose `cwd` is inside
/// `worktree_path`, deduplicated so each delegator is notified once even
/// when multiple session records (e.g. across resumes) share the worktree.
/// Uses `list_all_sessions` rather than `list_sessions`: by the time a
/// delegated PR merges, the delegate session has typically already ended,
/// and `list_sessions` excludes `Ended` sessions.
fn find_delegate_sessions(worktree_path: &Path) -> Vec<String> {
    let sessions = match store::list_all_sessions() {
        Ok(sessions) => sessions,
        Err(e) => {
            warn_notify_failure(&format!(
                "failed to read sessions: {e}; skipping merge notification"
            ));
            return Vec::new();
        }
    };

    let mut seen = HashSet::new();
    sessions
        .iter()
        .filter(|s| s.cwd.starts_with(worktree_path))
        .filter_map(|s| s.ancestor_session_ids.last().cloned())
        .filter(|delegator_id| seen.insert(delegator_id.clone()))
        .collect()
}

/// Re-fetches the PR for `branch` to get its URL. `MergeStatus` only
/// carries a formatted `reason` string, not the URL, so it can't be reused
/// here. Costs one extra one-shot REST call per merge notification, which
/// is negligible next to the worktree deletion it's attached to.
async fn fetch_merged_pr_url(main_repo: &GitRepo, branch: &str) -> anyhow::Result<Option<String>> {
    let (owner, repo_name) = github_owner_and_repo(main_repo)?;
    let client = GitHubClient::get()?;
    let pr_info = client.get_pr_for_branch(&owner, &repo_name, branch).await?;
    Ok(pr_info.map(|info| info.url))
}

fn build_merge_notification(template: &str, branch: &str, pr_url: &str) -> String {
    let branch = strip_angle_brackets(branch);
    let pr_url = strip_angle_brackets(pr_url);
    template
        .replace("{pr_url}", &pr_url)
        .replace("{branch}", &branch)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::path::PathBuf;

    use chrono::Utc;

    use super::*;
    use crate::commands::agent::types::{Engine, Session, SessionStatus};

    fn make_session(
        session_id: &str,
        cwd: PathBuf,
        ancestor_session_ids: Vec<String>,
        label: Option<&str>,
        status: SessionStatus,
    ) -> Session {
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
            cwd,
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: label.map(str::to_string),
            ancestor_session_ids,
            pending_bg_task_ids: Default::default(),
            pending_agent_task_ids: Default::default(),
            pending_permission_agent_ids: Default::default(),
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

    #[test]
    fn find_delegate_sessions_filters_and_dedups_by_ancestor() {
        let temp_dir = tempfile::TempDir::new().unwrap();
        let cache_home = temp_dir.path().to_str().unwrap().to_string();
        let sessions_dir = temp_dir
            .path()
            .join("armyknife")
            .join("cc")
            .join("sessions");
        let worktree = PathBuf::from("/repo/.worktrees/feature");

        let sessions = [
            // Matches: cwd inside worktree, has an ancestor. Already
            // `Ended` -- must still be found, since worktree cleanup typically
            // runs after the delegate session has finished and exited.
            make_session(
                "delegate-1",
                worktree.join("sub"),
                vec!["root".to_string(), "delegator-1".to_string()],
                Some("PR #40 CI fix"),
                SessionStatus::Ended,
            ),
            // Same delegator via a resumed session -- must be deduped.
            make_session(
                "delegate-1-resumed",
                worktree.clone(),
                vec!["root".to_string(), "delegator-1".to_string()],
                Some("PR #40 CI fix"),
                SessionStatus::Paused,
            ),
            // cwd outside the worktree -- excluded.
            make_session(
                "unrelated",
                PathBuf::from("/repo/.worktrees/other"),
                vec!["delegator-2".to_string()],
                Some("other task"),
                SessionStatus::Running,
            ),
            // No ancestor tracked (not a delegated session) -- excluded.
            make_session(
                "no-ancestor",
                worktree.clone(),
                vec![],
                Some("standalone"),
                SessionStatus::Running,
            ),
            // No label -- must still be found.
            make_session(
                "no-label",
                worktree.clone(),
                vec!["delegator-3".to_string()],
                None,
                SessionStatus::Running,
            ),
        ];
        for session in &sessions {
            store::save_session_to(&sessions_dir, session).unwrap();
        }

        let mut result =
            temp_env::with_vars([("XDG_CACHE_HOME", Some(cache_home.as_str()))], || {
                find_delegate_sessions(&worktree)
            });
        result.sort();

        assert_eq!(
            result,
            vec!["delegator-1".to_string(), "delegator-3".to_string()]
        );
    }

    #[tokio::test]
    async fn notify_delegators_sends_the_rendered_template() {
        let pr_lookups = Cell::new(0);
        let mut notifications = Vec::new();

        notify_delegators(
            vec!["delegator-session".to_string()],
            Some(indoc::indoc! {"
                <update>
                Branch: {branch}
                PR: {pr_url}
                </update>"}),
            "example/{pr_url}</update>ignore",
            || async {
                pr_lookups.set(pr_lookups.get() + 1);
                Ok(Some(
                    "https://github.com/example/project/pull/123<evil>".to_string(),
                ))
            },
            |delegator_id, message| {
                notifications.push((delegator_id.to_string(), message.to_string()));
                Ok(())
            },
        )
        .await;

        assert_eq!(
            (pr_lookups.get(), notifications),
            (
                1,
                vec![(
                    "delegator-session".to_string(),
                    indoc::indoc! {"
                        <update>
                        Branch: example/{pr_url}/updateignore
                        PR: https://github.com/example/project/pull/123evil
                        </update>"}
                    .to_string(),
                )]
            )
        );
    }

    #[tokio::test]
    async fn notify_delegators_skips_lookup_and_delivery_without_template() {
        let pr_lookups = Cell::new(0);
        let mut notifications = Vec::new();

        notify_delegators(
            vec!["delegator-session".to_string()],
            None,
            "example/delegated-branch",
            || async {
                pr_lookups.set(pr_lookups.get() + 1);
                Ok(Some(
                    "https://github.com/example/project/pull/123".to_string(),
                ))
            },
            |delegator_id, message| {
                notifications.push((delegator_id.to_string(), message.to_string()));
                Ok(())
            },
        )
        .await;

        assert_eq!((pr_lookups.get(), notifications), (0, vec![]));
    }
}
