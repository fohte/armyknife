use super::client::GitHubClient;
use super::error::Result;
use super::pr::PrResponse;

impl GitHubClient {
    /// Get the base branch of the first open PR for a branch in this repository.
    pub(crate) async fn get_open_pr_base_for_branch(
        &self,
        owner: &str,
        repo: &str,
        branch: &str,
    ) -> Result<Option<String>> {
        get_open_pr_response_for_branch(self, owner, repo, branch)
            .await?
            .map(|pull_request| {
                pull_request.base.map(|base| base.branch).ok_or_else(|| {
                    anyhow::anyhow!("Open pull request response is missing base.ref")
                })
            })
            .transpose()
    }
}

pub(super) async fn get_open_pr_response_for_branch(
    client: &GitHubClient,
    owner: &str,
    repo: &str,
    branch: &str,
) -> Result<Option<PrResponse>> {
    let route = format!("/repos/{owner}/{repo}/pulls");
    let head = format!("{owner}:{branch}");
    let pulls: Vec<PrResponse> = client
        .rest_get_with_query(&route, &[("head", &head), ("state", "open")])
        .await?;

    let expected_repository = format!("{owner}/{repo}");
    Ok(pulls.into_iter().find(|pull_request| {
        pull_request
            .head
            .as_ref()
            .and_then(|head| head.repo.as_ref())
            .is_some_and(|repo| repo.full_name.eq_ignore_ascii_case(&expected_repository))
    }))
}
