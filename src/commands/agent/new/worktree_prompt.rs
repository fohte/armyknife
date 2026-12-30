use anyhow::{Context, Result};
use std::future::Future;
use std::time::Duration;

use super::worktree_reuse::PreparedWorktreeAction;
use crate::infra::git::{GitRepo, get_main_branch_for_repo, github_owner_and_repo};
use crate::infra::github::GitHubClient;

const PR_BASE_LOOKUP_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) fn prompt_base_for_action(
    repo: &GitRepo,
    action: &PreparedWorktreeAction,
    prompt: Option<&str>,
) -> Option<String> {
    prompt_base_for_action_with(
        action,
        prompt,
        |branch| get_open_pr_base_for_branch(repo, branch),
        || get_main_branch_for_repo(repo),
    )
}

fn prompt_base_for_action_with(
    action: &PreparedWorktreeAction,
    prompt: Option<&str>,
    get_pr_base: impl FnOnce(&str) -> Result<Option<String>>,
    get_main_branch: impl FnOnce() -> Result<String>,
) -> Option<String> {
    let branch = match action {
        PreparedWorktreeAction::Reuse(prepared) => &prepared.worktree.branch,
        PreparedWorktreeAction::ExistingBranch(branch) => branch,
        PreparedWorktreeAction::Force | PreparedWorktreeAction::NewBranch(_) => return None,
    };

    resolve_prompt_base_with(prompt, branch, get_pr_base, get_main_branch)
}

fn resolve_prompt_base_with(
    prompt: Option<&str>,
    branch: &str,
    get_pr_base: impl FnOnce(&str) -> Result<Option<String>>,
    get_main_branch: impl FnOnce() -> Result<String>,
) -> Option<String> {
    prompt?;

    let base = match get_pr_base(branch) {
        Ok(Some(base)) => base,
        Ok(None) => match get_main_branch() {
            Ok(main_branch) => main_branch,
            Err(error) => {
                warn_prompt_base_lookup_failure(branch, error);
                return None;
            }
        },
        Err(error) => {
            warn_prompt_base_lookup_failure(branch, error);
            return None;
        }
    };

    Some(format!("origin/{base}"))
}

fn warn_prompt_base_lookup_failure(branch: &str, error: anyhow::Error) {
    tracing::warn!(
        event = "agent.new.prompt_base_lookup_failed",
        branch,
        error = %format!("{error:#}"),
        "failed to resolve the base branch for the session prompt"
    );
}

fn get_open_pr_base_for_branch(repo: &GitRepo, branch: &str) -> Result<Option<String>> {
    let (owner, repo_name) = github_owner_and_repo(repo)
        .context("Failed to read the GitHub owner and repository from origin")?;

    let client = tokio::task::block_in_place(|| {
        GitHubClient::get().context("Failed to initialize the GitHub client")
    })?;
    block_on_prompt_base_lookup(query_open_pr_base(
        client,
        &owner,
        &repo_name,
        branch,
        PR_BASE_LOOKUP_TIMEOUT,
    ))
}

fn block_on_prompt_base_lookup<F: Future>(future: F) -> F::Output {
    tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(future))
}

async fn query_open_pr_base(
    client: &GitHubClient,
    owner: &str,
    repo: &str,
    branch: &str,
    timeout: Duration,
) -> Result<Option<String>> {
    tokio::time::timeout(
        timeout,
        client.get_open_pr_base_for_branch(owner, repo, branch),
    )
    .await
    .context("Timed out while looking up the open pull request base")?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::new::session_context::resolve_prompt;
    use crate::commands::agent::new::worktree_reuse::{
        PreparedWorktreeAction, prepare_worktree_action, select_explicit_branch_action,
        select_worktree_action,
    };
    use crate::commands::agent::new::worktree_reuse_guard::WorktreeUsage;
    use crate::infra::github::GitHubMockServer;
    use crate::shared::worktree::LinkedWorktree;
    use indoc::formatdoc;
    use rstest::rstest;
    use std::path::PathBuf;

    const BRANCH: &str = "team-topic-example";
    const PROMPT: &str = "Continue the example change";
    const PARENT_CWD: &str = "/workspace/sample-repo";
    const NEW_WORKTREE_CWD: &str = "/workspace/sample-repo/.worktrees/team-topic-example";
    const REUSED_WORKTREE_CWD: &str = "/workspace/sample-repo/.worktrees/existing-topic";

    #[derive(Clone, Copy, Debug)]
    enum PullRequestLookupCase {
        NoOpenPullRequest,
        ApiError,
        Timeout,
    }

    fn linked_worktree() -> LinkedWorktree {
        LinkedWorktree {
            name: "existing-topic".to_string(),
            path: PathBuf::from(REUSED_WORKTREE_CWD),
            branch: BRANCH.to_string(),
            commit: "abcdef0".to_string(),
        }
    }

    fn select_and_prepare_existing_branch_action(
        watch_web_explicit_branch: bool,
        reuse_existing_worktree: bool,
    ) -> PreparedWorktreeAction {
        let linked_worktree = linked_worktree();
        let list_linked_worktrees = || {
            if reuse_existing_worktree {
                Ok(vec![linked_worktree])
            } else {
                Ok(Vec::new())
            }
        };

        let action = if watch_web_explicit_branch {
            select_explicit_branch_action(BRANCH, |branch| branch == BRANCH, list_linked_worktrees)
                .expect("explicit branch selection should succeed")
        } else {
            select_worktree_action(
                "topic-example",
                "team-",
                false,
                |branch| branch == BRANCH,
                list_linked_worktrees,
            )
            .expect("CLI branch selection should succeed")
        };

        prepare_worktree_action(
            action,
            watch_web_explicit_branch,
            |path| Ok(path.to_path_buf()),
            |_, _| Ok(WorktreeUsage::Free),
            |_, _| Ok(()),
        )
        .expect("selected worktree action should be prepared")
    }

    fn action_branch_and_cwd(action: &PreparedWorktreeAction) -> Option<(String, String)> {
        match action {
            PreparedWorktreeAction::Reuse(prepared) => Some((
                prepared.worktree.branch.clone(),
                prepared.worktree.path.to_string_lossy().into_owned(),
            )),
            PreparedWorktreeAction::ExistingBranch(branch) => {
                Some((branch.clone(), NEW_WORKTREE_CWD.to_string()))
            }
            PreparedWorktreeAction::Force | PreparedWorktreeAction::NewBranch(_) => None,
        }
    }

    fn resolve_selected_branch_prompt(
        action: &PreparedWorktreeAction,
        get_pr_base: impl FnOnce(&str) -> Result<Option<String>>,
        get_main_branch: impl FnOnce() -> Result<String>,
    ) -> Option<String> {
        let (branch, cwd) = action_branch_and_cwd(action)?;
        let base = prompt_base_for_action_with(action, Some(PROMPT), get_pr_base, get_main_branch);
        resolve_prompt(
            Some(PROMPT),
            Some(&branch),
            base.as_deref(),
            PARENT_CWD,
            &cwd,
        )
    }

    fn expected_prompt(cwd: &str, base: Option<&str>) -> String {
        let context = if let Some(base) = base {
            formatdoc! {"
                - Working directory: {cwd}
                - Branch: team-topic-example
                - Base: {base}
                - Parent working directory: /workspace/sample-repo"
            }
        } else {
            formatdoc! {"
                - Working directory: {cwd}
                - Branch: team-topic-example
                - Parent working directory: /workspace/sample-repo"
            }
        };
        formatdoc! {"
            Continue the example change

            <session-context>
            {context}
            </session-context>"
        }
    }

    #[rstest]
    #[case::cli_new_worktree(false, false, NEW_WORKTREE_CWD)]
    #[case::cli_reused_worktree(false, true, REUSED_WORKTREE_CWD)]
    #[case::watch_web_new_worktree(true, false, NEW_WORKTREE_CWD)]
    #[case::watch_web_reused_worktree(true, true, REUSED_WORKTREE_CWD)]
    #[tokio::test(flavor = "multi_thread")]
    async fn existing_branch_prompt_uses_the_open_pull_request_base(
        #[case] watch_web_explicit_branch: bool,
        #[case] reuse_existing_worktree: bool,
        #[case] expected_cwd: &str,
    ) {
        let server = GitHubMockServer::start().await;
        server
            .repo("sample-owner", "sample-repo")
            .list_open_pull_requests_with_head_repositories_and_bases(
                BRANCH,
                &[
                    ("contributor/sample-repo", "fork-base"),
                    ("sample-owner/sample-repo", "stack-base-first"),
                    ("sample-owner/sample-repo", "stack-base-second"),
                ],
            )
            .await;
        let client = server.client();

        let action = select_and_prepare_existing_branch_action(
            watch_web_explicit_branch,
            reuse_existing_worktree,
        );
        let prompt = resolve_selected_branch_prompt(
            &action,
            |branch| {
                block_on_prompt_base_lookup(query_open_pr_base(
                    &client,
                    "sample-owner",
                    "sample-repo",
                    branch,
                    PR_BASE_LOOKUP_TIMEOUT,
                ))
            },
            || Ok("main".to_string()),
        );

        let expected = expected_prompt(expected_cwd, Some("origin/stack-base-first"));
        assert_eq!(prompt, Some(expected));
    }

    #[rstest]
    #[tokio::test(flavor = "multi_thread")]
    async fn prompt_base_lookup_runs_from_the_watch_web_blocking_pool() {
        let server = GitHubMockServer::start().await;
        server
            .repo("sample-owner", "sample-repo")
            .list_open_pull_requests_with_bases(BRANCH, &["stack-base-example"])
            .await;
        let client = server.client();

        let base = tokio::task::spawn_blocking(move || {
            block_on_prompt_base_lookup(query_open_pr_base(
                &client,
                "sample-owner",
                "sample-repo",
                BRANCH,
                PR_BASE_LOOKUP_TIMEOUT,
            ))
        })
        .await
        .expect("blocking task should complete")
        .expect("open pull request lookup should succeed");

        assert_eq!(base.as_deref(), Some("stack-base-example"));
    }

    #[rstest]
    fn origin_lookup_failure_keeps_the_prompt_launchable_without_a_base() {
        let action = PreparedWorktreeAction::ExistingBranch(BRANCH.to_string());
        let prompt = resolve_selected_branch_prompt(
            &action,
            |_| Err(anyhow::anyhow!("origin remote is unavailable")),
            || Ok("main".to_string()),
        );

        assert_eq!(prompt, Some(expected_prompt(NEW_WORKTREE_CWD, None)));
    }

    #[rstest]
    #[case::no_open_pull_request(PullRequestLookupCase::NoOpenPullRequest, Some("origin/main"))]
    #[case::api_error(PullRequestLookupCase::ApiError, None)]
    #[case::timeout(PullRequestLookupCase::Timeout, None)]
    #[tokio::test(flavor = "multi_thread")]
    async fn pull_request_lookup_outcomes_keep_the_prompt_launchable(
        #[case] lookup_case: PullRequestLookupCase,
        #[case] expected_base: Option<&str>,
    ) {
        let server = GitHubMockServer::start().await;
        let repo = server.repo("sample-owner", "sample-repo");
        let timeout = match lookup_case {
            PullRequestLookupCase::NoOpenPullRequest => {
                repo.list_open_pull_requests_empty_for_branch(BRANCH).await;
                PR_BASE_LOOKUP_TIMEOUT
            }
            PullRequestLookupCase::ApiError => {
                repo.list_open_pull_requests_error_for_branch(BRANCH, 500)
                    .await;
                PR_BASE_LOOKUP_TIMEOUT
            }
            PullRequestLookupCase::Timeout => {
                repo.list_open_pull_requests_with_delay(BRANCH, Duration::from_millis(100))
                    .await;
                Duration::from_millis(1)
            }
        };

        let client = server.client();
        let action = PreparedWorktreeAction::ExistingBranch(BRANCH.to_string());
        let prompt = resolve_selected_branch_prompt(
            &action,
            |branch| {
                block_on_prompt_base_lookup(query_open_pr_base(
                    &client,
                    "sample-owner",
                    "sample-repo",
                    branch,
                    timeout,
                ))
            },
            || Ok("main".to_string()),
        );

        assert_eq!(
            prompt,
            Some(expected_prompt(NEW_WORKTREE_CWD, expected_base))
        );
    }

    #[rstest]
    fn promptless_start_does_not_query_for_a_pull_request() {
        let mut pr_lookup_called = false;
        let action = PreparedWorktreeAction::ExistingBranch(BRANCH.to_string());

        let base = prompt_base_for_action_with(
            &action,
            None,
            |_| {
                pr_lookup_called = true;
                Ok(Some("stack-base-example".to_string()))
            },
            || Ok("main".to_string()),
        );

        assert_eq!((base, pr_lookup_called), (None, false));
    }
}
